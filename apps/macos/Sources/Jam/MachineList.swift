import SwiftUI

struct SidebarAddIcon: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var hovered = false

  var body: some View {
    Image(systemName: "plus")
      .foregroundStyle(Color.primary.opacity(hovered ? 1 : 0.65))
      .shadow(color: Color.primary.opacity(hovered ? 0.5 : 0), radius: 3)
      .frame(width: 28, height: 28).contentShape(Rectangle())
      .onHover { hovered = $0 }
      .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovered)
  }
}

struct RemoteUnavailable: View {
  let name: String
  let status: String
  let canReconnect: Bool
  let reconnect: () -> Void
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var symbol: String {
    switch status {
    case "Offline", "Disconnected": return "network.slash"
    case "Connecting…", "Reconnecting…", "Retrying…": return "network"
    default:
      return status.hasSuffix("…") ? "arrow.triangle.2.circlepath" : "exclamationmark.triangle"
    }
  }

  var body: some View {
    VStack(spacing: 6) {
      Image(systemName: symbol).font(.system(size: 36)).foregroundStyle(.secondary)
        .padding(.bottom, 8).accessibilityHidden(true)
      Text(status).font(.title2.weight(.semibold))
      Text(name).foregroundStyle(.secondary)
      if canReconnect && !status.hasSuffix("…") {
        Button("Reconnect", action: reconnect).padding(.top, 12).transition(.opacity)
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
      .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: status)
  }
}

struct MachineList: View {
  @EnvironmentObject var store: Store
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var hoveredMachine: String?
  private var motion: Animation? {
    reduceMotion ? nil : .timingCurve(0.22, 0.8, 0.25, 1, duration: 0.24)
  }

  var body: some View {
    VStack(spacing: 4) {
      HStack {
        Text("MACHINES").font(.caption).foregroundStyle(.secondary)
        Spacer()
        Button {
          if let preview = store.uiDebug {
            preview.dialog = .addMachine
            return
          }
          store.inspectingRemote = false
          store.editingRemote = nil
          store.showRemote = true
        } label: {
          SidebarAddIcon()
        }.buttonStyle(.plain).accessibilityLabel("Add Machine").help("Add Machine")
      }.padding(.leading, 12).padding(.trailing, 4).padding(.top, 2)
      ScrollView {
        VStack(spacing: 2) {
          row(id: "", name: "Local", connected: store.connected)
            .jamContextMenu { store.machineMenu("") }
          ForEach(store.remotes) { remote in
            row(
              id: remote.id, name: remote.name,
              connected: store.remoteMessages[remote.id] == "Connected"
            )
            .jamContextMenu { store.machineMenu(remote.id) }
            .transition(.opacity.combined(with: .move(edge: .bottom)))
          }
        }.padding(.horizontal, 6)
      }.scrollIndicators(.hidden)
        .frame(height: min(160, CGFloat(store.remotes.count + 1) * 30))
    }.padding(.bottom, 8)
      .animation(motion, value: store.remotes.map(\.id))
  }

  private func row(id: String, name: String, connected: Bool) -> some View {
    let actions = store.machineActions(id)
    let presentation = store.machinePresentation(id)
    let warning = presentation.warning
    let content = HStack(spacing: 8) {
      Circle().fill(
        actions.needsUpdate || warning
          ? Color.yellow : connected ? Color.green : Color.secondary.opacity(0.5)
      ).frame(
        width: 6, height: 6)
      MachineIcon(os: store.remoteOS(id), size: 16)
      Text(name).lineLimit(1)
      Spacer(minLength: 0)
      HStack(spacing: 4) {
        if let label = presentation.label {
          Text(label)
            .font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
        }
        if store.serverBusy.contains(id)
          || presentation.isAttempting
          || (!warning && (store.scheduledServerUpdates.contains(id) || actions.needsUpdate))
        {
          ZStack {
            if store.serverBusy.contains(id) {
              ProgressView().controlSize(.mini)
            } else if presentation.isAttempting {
              ProgressView().controlSize(.mini).help(
                presentation.label ?? "Connecting")
            } else if store.scheduledServerUpdates.contains(id) {
              Image(systemName: "clock").foregroundStyle(.secondary).help(
                "Update scheduled for when all sessions end")
            } else {
              Image(systemName: "arrow.down.circle").foregroundStyle(.yellow).help(
                "Server update available")
            }
          }.frame(width: 24, height: 24)
        }
        if warning && !actions.busy {
          Image(systemName: "exclamationmark.triangle")
            .foregroundStyle(.yellow).frame(width: 24, height: 24)
        }
      }.fixedSize(horizontal: true, vertical: false)
    }.padding(.horizontal, 8).frame(maxWidth: .infinity, maxHeight: .infinity)
      .contentShape(Rectangle())
    return HStack(spacing: 0) {
      if id.isEmpty {
        content
      } else {
        Button {
          if let preview = store.uiDebug {
            preview.present(.inspect)
          } else {
            store.openServerDetails(id)
          }
        } label: {
          content
        }
        .buttonStyle(.plain).disabled(actions.busy).accessibilityLabel(name)
        .accessibilityValue(presentation.label ?? "")
      }
      if !warning && !id.isEmpty && connected && store.remotePersistence[id] == false {
        if let preview = store.uiDebug {
          Button {
            preview.dialog = .persistence
          } label: {
            Image(systemName: "exclamationmark.triangle")
          }.buttonStyle(.plain)
        } else {
          MachinePersistenceWarning(endpoint: id, name: name)
            .frame(width: 24, height: 24).padding(.trailing, 8)
        }
      }
    }.font(.caption).frame(height: 28)
      .background(
        RoundedRectangle(cornerRadius: 6)
          .fill(Color.primary.opacity(hoveredMachine == id ? 0.055 : 0))
      )
      .contentShape(Rectangle())
      .onHover { inside in
        if inside { hoveredMachine = id } else if hoveredMachine == id { hoveredMachine = nil }
      }
      .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hoveredMachine == id)
      .accessibilityElement(children: .contain)
      .accessibilityLabel(name)
      .accessibilityIdentifier("machine." + (id.isEmpty ? "local" : id))
      .debugAnchor(store.isUIPreview ? (id.isEmpty ? "local" : "machine") : nil)

  }
}

/// Keep the explanation beside the warning, without selecting the machine row.
struct MachinePersistenceWarning: View {
  let endpoint: String
  let name: String
  @EnvironmentObject var store: Store
  @State private var presented = false

  var body: some View {
    Button {
      presented.toggle()
    } label: {
      Image(systemName: "exclamationmark.triangle")
        .foregroundStyle(.secondary)
        .frame(width: 24, height: 24).contentShape(Rectangle())
    }.buttonStyle(.plain)
      .accessibilityLabel("Session persistence warning for \(name)")
      .help("Session persistence is not enabled. Click for details.")
      .popover(isPresented: $presented, arrowEdge: .trailing) {
        VStack(alignment: .leading, spacing: 12) {
          Text("Session persistence is not enabled").font(.headline)
          Text(
            "\(name) is connected, but its terminals may stop when you log out of the remote machine."
          )
          HStack {
            Spacer()
            if store.enablingPersistence.contains(endpoint) {
              ProgressView().controlSize(.small)
            }
            Button("Enable Persistence") { store.enableRemotePersistence(endpoint) }
              .disabled(store.enablingPersistence.contains(endpoint))
          }
        }.font(.callout).padding(16).frame(width: 310)
      }
  }
}

private struct MachineMenuState: Equatable {
  let actions: MachineActions
  let unavailable: Bool
  let scheduled: Bool
  let remote: RemoteMachine?
  let offerPersistence: Bool
}

extension Store {
  private func machineMenuState(_ endpoint: String) -> MachineMenuState {
    let actions = machineActions(endpoint)
    let remote = remotes.first { $0.id == endpoint }
    return MachineMenuState(
      actions: actions,
      unavailable: actions.status?.state == "inspection_failed"
        || (endpoint.isEmpty && localTimeout != nil),
      scheduled: scheduledServerUpdates.contains(endpoint), remote: remote,
      offerPersistence: remote?.os?.platform == "linux" && remotePersistence[endpoint] == false)
  }

  func machineMenu(_ endpoint: String) -> NSMenu {
    let menu = JamLiveMenu()
    let initial = machineMenuState(endpoint)
    populateMenu(menu, endpoint: endpoint, snapshot: initial)
    // Read the new values after @Published has committed its change. Only an open menu subscribes.
    menu.updates = objectWillChange.receive(on: DispatchQueue.main)
      .compactMap { [weak self] _ in self?.machineMenuState(endpoint) }
      .prepend(initial).removeDuplicates().dropFirst()
      .compactMap { [weak self] snapshot -> NSMenu? in
        guard let self else { return nil }
        let next = NSMenu()
        self.populateMenu(next, endpoint: endpoint, snapshot: snapshot)
        return next
      }.eraseToAnyPublisher()
    return menu
  }

  private func populateMenu(_ menu: NSMenu, endpoint: String, snapshot: MachineMenuState) {
    guard endpoint.isEmpty || snapshot.remote != nil else { return }
    menu.autoenablesItems = false
    let state = snapshot.actions
    func add(
      _ title: String, _ enabled: Bool = true, preview: ((UIDebugControls) -> Void)? = nil,
      _ action: @escaping () -> Void
    ) {
      let item = SidebarMenuItem(title: title) { [weak self] in
        guard let self else { return }
        if self.isUIPreview {
          guard let controls = self.uiDebug else { return }
          controls.localServer = endpoint.isEmpty
          controls.dialog = nil
          preview?(controls)
          return
        }
        action()
      }
      item.isEnabled = enabled
      menu.addItem(item)
    }
    if state.status?.blocked != true {
      let status: String?
      if endpoint.isEmpty && snapshot.unavailable {
        status = "Offline"
      } else if state.incompatibleServer {
        status = "Server update required"
      } else if !state.connected {
        status = state.connecting ? "Connecting…" : "Offline"
      } else if state.checking {
        status = "Checking server…"
      } else if let server = state.status, server.running, server.compatible,
        server.availableBuild != nil
      {
        status = state.needsUpdate ? "Update available" : "Server is up to date"
      } else {
        status = nil
      }
      if let status { add(status, false) {} }
    }
    if state.status?.state == "client_update_required" {
      add(
        "Update Jam…", !state.busy, preview: { $0.upgrade("Required") },
        {
          self.appUpgrade.check()
        })
    } else if state.status?.blocked == true {
      add(
        "Take Over Server…", state.canTakeover, preview: { $0.dialog = .takeover },
        {
          self.reconnectMachine(endpoint)
        })
    }
    if snapshot.unavailable || !endpoint.isEmpty {
      add(
        "Server Details…", !state.busy, preview: { $0.dialog = .inspect },
        {
          self.openServerDetails(endpoint)
        })
    }
    add(
      "Update Server…", state.canUpdate, preview: { $0.dialog = .serverUpdate },
      {
        self.showServerAction(endpoint, kind: .update)
      })
    if snapshot.scheduled {
      add(
        "Cancel Scheduled Update", state.canRestart, preview: { $0.options.remote = "Connected" },
        {
          self.scheduledServerUpdates.remove(endpoint)
        })
    }
    add(
      "Restart Server…", state.canRestart, preview: { $0.dialog = .restart },
      {
        self.showServerAction(endpoint, kind: .restart)
      })
    menu.addItem(.separator())
    add(
      "Reconnect", state.canReconnect, preview: { $0.options.remote = "Connected" },
      {
        if endpoint.isEmpty {
          self.openMachineStatus(endpoint)
        } else {
          self.connectRemote(endpoint)
        }
      })
    if let remote = snapshot.remote {
      add(
        "Disconnect", state.canDisconnect, preview: { $0.options.remote = "Disconnected" },
        {
          self.disconnectRemote(endpoint)
        })
      if snapshot.offerPersistence {
        add(
          "Enable Persistence", state.canRestart, preview: { $0.options.remote = "Connected" },
          {
            self.enableRemotePersistence(endpoint)
          })
      }
      add(
        "Edit Remote…", state.canRestart, preview: { $0.dialog = .editMachine },
        {
          self.inspectingRemote = false
          self.editingRemote = remote
          self.showRemote = true
        })
      add(
        "Remove Remote", !state.busy, preview: { $0.dialog = .removeMachine },
        {
          self.removeRemote(endpoint)
        })
    }
  }
}
