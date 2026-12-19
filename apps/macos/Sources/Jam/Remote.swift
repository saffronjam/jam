import AppKit
import CJam
import SwiftUI
import os

private let remoteLog = Logger(subsystem: "dev.saffronjam.jam", category: "remote")
private let endpointQueueLock = NSLock()
private var endpointQueues: [String: DispatchQueue] = [:]
func endpointQueue(_ endpoint: String) -> DispatchQueue {
  endpointQueueLock.lock()
  defer { endpointQueueLock.unlock() }
  if let queue = endpointQueues[endpoint] { return queue }
  let queue = DispatchQueue(label: "jam.control." + endpoint)
  endpointQueues[endpoint] = queue
  return queue
}

struct RemoteMachine: Identifiable, Decodable, Equatable {
  let id: String
  let name: String
  let destination: String
  var os: MachineOS? = nil
}
func remoteCommand(_ command: [String: String]) -> [String: Any] {
  guard let data = try? JSONSerialization.data(withJSONObject: command) else { return [:] }
  let text = nativeString(jam_remote(String(decoding: data, as: UTF8.self)))
  return (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:]
}
extension Store {
  func remoteOS(_ endpoint: String) -> MachineOS? {
    remotes.first { $0.id == endpoint }?.os
  }
  private func recordRemoteResult(_ id: String, error: String?, connecting: Bool) {
    if let error {
      // One warning per failure episode even if SSH varies its error on each retry.
      if loggedRemoteFailures.insert(id).inserted {
        let stage = connecting ? "connect" : "read state"
        remoteLog.warning(
          "Remote \(id, privacy: .public) failed to \(stage, privacy: .public): \(error, privacy: .private)"
        )
      }
    } else {
      loggedRemoteFailures.remove(id)
    }
    let message = error ?? "Connected"
    if remoteMessages[id] != message { remoteMessages[id] = message }
  }

  func disconnectRemote(_ id: String) {
    appUpgrade.forgetRequirement(endpoint: id)
    remoteConnectionGenerations[id, default: 0] &+= 1
    remoteConnecting.remove(id)
    remoteLoading.remove(id)
    loggedRemoteFailures.remove(id)
    pausedRemotes.insert(id)
    remoteMessages[id] = "Disconnected"
    DispatchQueue.global().async { _ = remoteCommand(["action": "disconnect", "id": id]) }
  }
  func observePersistence(_ reply: [String: Any], endpoint: String, previous: Bool?) {
    // Enable Persistence may have completed while this probe ran.
    if remotePersistence[endpoint] == previous, let persistent = reply["persistent"] as? Bool,
      previous != persistent
    {
      remotePersistence[endpoint] = persistent
    }
  }

  func enableRemotePersistence(_ id: String) {
    guard enablingPersistence.insert(id).inserted else { return }
    DispatchQueue.global().async {
      let reply = remoteCommand(["action": "enable_persistence", "id": id])
      DispatchQueue.main.async {
        self.enablingPersistence.remove(id)
        if let error = reply["error"] as? String {
          self.error = error
        } else {
          self.remotePersistence[id] = true
          self.remoteNext[id] = .distantPast
          self.refreshRemotes()
        }
      }
    }
  }
  func reloadRemotes() {
    let text = nativeString(jam_remote("{\"action\":\"list\"}"))
    remotes = (try? JSONDecoder().decode([RemoteMachine].self, from: Data(text.utf8))) ?? []
    appUpgrade.retainRequirements(endpoints: Set(remotes.map(\.id)))
    for remote in remotes {
      if !workspaces.contains(where: { $0.id.hasPrefix(remote.id + "|") }),
        let data = JamDefaults.shared.data(forKey: "remoteState." + remote.id),
        let state = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
      {
        apply(state, endpoint: remote.id)
      }
    }
  }
  func removeRemote(_ id: String) {
    DispatchQueue.global().async {
      let result = remoteCommand(["action": "remove", "id": id])
      DispatchQueue.main.async {
        if let error = result["error"] as? String {
          self.error = error
          return
        }
        self.appUpgrade.forgetRequirement(endpoint: id)
        self.workspaces.removeAll { $0.id.hasPrefix(id + "|") }
        self.workspaceCreations = self.workspaceCreations.filter { $0.value.endpoint != id }
        self.workspaceRemovals = self.workspaceRemovals.filter {
          WorkspaceSelection.endpoint(of: $0.key) != id
        }
        self.loadedRemotes.remove(id)
        self.remoteConnecting.remove(id)
        self.remoteLoading.remove(id)
        self.loggedRemoteFailures.remove(id)
        self.remoteConnectionGenerations[id, default: 0] &+= 1
        self.panes = self.panes.filter { !$0.key.hasPrefix(id + "|") }
        self.reloadRemotes()
      }
    }
  }
  func connectRemote(_ id: String) {
    pausedRemotes.remove(id)
    guard let remote = remotes.first(where: { $0.id == id }), !remoteLoading.contains(id) else {
      return
    }
    remoteLoading.insert(id)
    remoteConnecting.insert(id)
    remoteConnectionGenerations[id, default: 0] &+= 1
    let connectionGeneration = remoteConnectionGenerations[id, default: 0]
    capabilitiesByEndpoint.removeValue(forKey: id)
    let persistence = remotePersistence[id]
    DispatchQueue.global().async {
      let result = remoteCommand([
        "action": "connect", "id": remote.id,
        "askpass": Bundle.main.executableURL?.path ?? "",
        "artifacts": Bundle.main.bundleURL.appendingPathComponent("Contents/Resources/remote").path,
      ])
      DispatchQueue.main.async {
        guard self.remoteConnectionGenerations[id, default: 0] == connectionGeneration,
          self.remotes.contains(where: { $0.id == id })
        else { return }
        self.remoteLoading.remove(id)
        self.remoteConnecting.remove(id)
        // An SSH handshake alone does not make cached activity live.
        if let error = result["error"] as? String {
          self.recordRemoteResult(id, error: error, connecting: true)
        }
        if let required = result["upgrade_required"] as? [String: Any],
          let minimum = required["minimum"] as? String
        {
          self.appUpgrade.requireClientUpgrade(endpoint: id, minimum: minimum, manual: true)
        }
        self.observePersistence(result, endpoint: id, previous: persistence)
        if result["error"] == nil {
          self.appUpgrade.forgetRequirement(endpoint: id)
          self.observeServer(result["HostInfo"] as? [String: Any], endpoint: id)
          self.refreshServerAfterConnection(id)
        }
        self.remoteNext[id] = .distantPast
        self.refreshRemotes()
        if self.currentEndpoint == id { self.refreshCapabilities(force: true) }
      }
    }
  }
  func refreshRemotes() {
    for remote in remotes
    where !pausedRemotes.contains(remote.id) && !remoteLoading.contains(remote.id)
      && !serverBusy.contains(remote.id)
      && serverStatuses[remote.id]?.blocked != true
      && (remoteNext[remote.id] ?? .distantPast) < Date()
    {
      remoteLoading.insert(remote.id)
      if remoteMessages[remote.id] != "Connected" { remoteConnecting.insert(remote.id) }
      let connectionGeneration = remoteConnectionGenerations[remote.id, default: 0]
      let persistence = remotePersistence[remote.id]
      let orderGeneration = workspaceOrderGeneration
      let creationEpoch = workspaceCreationEpochs[remote.id] ?? 0
      let settings = config?.hostSettings
      DispatchQueue.global().async {
        let connection = remoteCommand([
          "action": "connect", "id": remote.id,
          "artifacts": Bundle.main.bundleURL.appendingPathComponent("Contents/Resources/remote")
            .path,
        ])
        let agents =
          connection["error"] == nil
          ? configureHost(
            settings, endpoint: remote.id,
            incarnation: (connection["HostInfo"] as? [String: Any])?["incarnation"] as? String)
          : nil
        let state = connection["error"] == nil ? rpc("State", endpoint: remote.id) : connection
        let snapshot = state["State"] as? [String: Any]
        let encoded = snapshot.flatMap {
          try? JSONSerialization.data(withJSONObject: $0, options: .sortedKeys)
        }
        DispatchQueue.main.async {
          guard self.remoteConnectionGenerations[remote.id, default: 0] == connectionGeneration
          else { return }
          self.remoteLoading.remove(remote.id)
          if self.remoteConnecting.contains(remote.id) { self.remoteConnecting.remove(remote.id) }
          guard self.remotes.contains(where: { $0.id == remote.id }) else { return }
          if let error = state["error"] as? String {
            if let required = connection["upgrade_required"] as? [String: Any],
              let minimum = required["minimum"] as? String
            {
              self.appUpgrade.requireClientUpgrade(
                endpoint: remote.id, minimum: minimum, manual: false)
            }
            self.recordRemoteResult(remote.id, error: error, connecting: connection["error"] != nil)
            self.checkServer(remote.id)
            let delay = min(30, (self.remoteDelay[remote.id] ?? 0.5) * 2)
            self.remoteDelay[remote.id] = delay
            self.remoteNext[remote.id] = Date().addingTimeInterval(
              delay * Double.random(in: 0.8...1.2))
          } else {
            self.appUpgrade.forgetRequirement(endpoint: remote.id)
            if let agents, self.availableAgents[remote.id] != agents {
              self.availableAgents[remote.id] = agents
            }
            self.observePersistence(connection, endpoint: remote.id, previous: persistence)
            if !self.ready { self.ready = true }
            self.remoteDelay[remote.id] = 0.5
            self.remoteNext[remote.id] = Date().addingTimeInterval(0.6)
            if let host = connection["HostInfo"] as? [String: Any] {
              self.remoteHomes[remote.id] = host["home"] as? String
            }
            if let value = snapshot {
              if self.draggingTab == nil && self.draggingPane == nil && !self.reorderingWorkspaces
                && self.workspaceOrderGeneration == orderGeneration
                && self.workspaceCreationEpochs[remote.id, default: 0] == creationEpoch
              {
                self.observeServer(connection["HostInfo"] as? [String: Any], endpoint: remote.id)
                let changed = self.appliedPolls[remote.id] != encoded
                self.applyPoll(
                  value, encoded: encoded, endpoint: remote.id, creationEpoch: creationEpoch)
                if self.remoteMessages[remote.id] != "Connected" {
                  self.recordRemoteResult(remote.id, error: nil, connecting: false)
                  self.refreshServerAfterConnection(remote.id)
                }
                if changed, let encoded {
                  JamDefaults.shared.set(encoded, forKey: "remoteState." + remote.id)
                }
                if !self.loadedRemotes.contains(remote.id) {
                  self.loadedRemotes.insert(remote.id)
                  if self.currentEndpoint == remote.id { self.refreshCapabilities(force: true) }
                }
              }
            }
          }
        }
      }
    }
  }
}
