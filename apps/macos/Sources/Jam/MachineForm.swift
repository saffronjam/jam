import AppKit
import SwiftUI

struct MachineOS: Codable, Equatable {
  let platform: String
  let distro: String
  let system: String
  let arch: String
  var icon: String? {
    if platform == "macos" { return "apple" }
    guard platform == "linux" else { return nil }
    switch distro {
    case "ubuntu", "debian", "fedora", "almalinux", "centos", "linuxmint", "nixos": return distro
    case "rhel": return "redhat"
    case "rocky": return "rockylinux"
    case "arch": return "archlinux"
    case "opensuse", "opensuse-leap", "opensuse-tumbleweed": return "opensuse"
    default: return "linux"
    }
  }
}

struct MachineIcon: View {
  let os: MachineOS?
  let size: CGFloat
  private static let images: [String: NSImage] = {
    var images: [String: NSImage] = [:]
    for name in [
      "apple", "ubuntu", "debian", "fedora", "redhat", "rockylinux", "almalinux", "centos",
      "archlinux", "opensuse", "linuxmint", "nixos", "linux",
    ] {
      if let url = Bundle.main.url(
        forResource: name, withExtension: "svg", subdirectory: "machine-icons"),
        let image = NSImage(contentsOf: url)
      {
        image.isTemplate = true
        images[name] = image
      }
    }
    return images
  }()
  static func image(for os: MachineOS?) -> NSImage? { os?.icon.flatMap { images[$0] } }
  var body: some View {
    Group {
      if let image = Self.image(for: os) {
        Image(nsImage: image).renderingMode(.template).resizable().scaledToFit()
      } else {
        Image(systemName: "desktopcomputer").resizable().scaledToFit()
      }
    }.frame(width: size, height: size).accessibilityHidden(true)
  }
}

enum MachineChoice: String, Decodable {
  case connect, install, start, upgrade, takeover, recover
  case upgradeStopped = "upgrade_stopped"
  case updateClient = "update_client"
  var title: String {
    switch self {
    case .connect: return "Connect"
    case .install: return "Install & Connect"
    case .start: return "Start & Connect"
    case .upgrade, .upgradeStopped: return "Upgrade & Connect"
    case .takeover: return "Take Over"
    case .recover: return "Recover & Connect"
    case .updateClient: return "Update Jam…"
    }
  }
  var interrupts: Bool { [.takeover, .upgrade, .recover].contains(self) }
}

struct MachineInspection: Decodable {
  struct Version: Decodable {
    let releaseVersion: String?
    let build: String?
    let serverBuild: String?
  }
  struct Identity: Decodable { let executable: String? }
  let info: Version?
  let installedInfo: Version?
  let identity: Identity?
  let minimumVersion: String?
  let installedVersion: String?
  let clientVersion: String
  let availableVersion: String?
  let availableBuild: String?
  let running: Bool?
  let installed: Bool?
  let terminals: Int?
  let workspaces: Int?
  let actions: [MachineChoice]
  let problem: String?
  static func decode(_ data: Data) throws -> Self {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(Self.self, from: data)
  }

  func versionLabel(_ version: String?, build: String?) -> String {
    let release = version ?? "Unknown version"
    if actions.contains(.upgrade) || actions.contains(.upgradeStopped),
      version == availableVersion,
      (info?.releaseVersion ?? installedVersion) == availableVersion, let build
    {
      return "\(release) (\(build.prefix(8)))"
    }
    return release
  }
  var serverStatus: String {
    if running == true { return "Running" }
    if installed == true { return "Stopped" }
    return running == false && installed == false ? "Not installed" : "Unknown"
  }

  var serverVersion: String? {
    if running == true {
      return versionLabel(info?.releaseVersion, build: info?.build)
    }
    guard installed == true else { return nil }
    return versionLabel(installedVersion, build: installedInfo?.serverBuild ?? installedInfo?.build)
  }
  var explanation: String? {
    if let problem { return problem }
    if actions.contains(.updateClient) {
      return minimumVersion.map { "Update this client to \($0) or later to connect." }
        ?? "Update this client to connect."
    }
    if actions.contains(.install) { return "Install the server under your account and start it." }
    if actions.contains(.start) && actions.contains(.upgradeStopped) {
      return "Start the installed server, or upgrade it before connecting."
    }
    if actions.contains(.start) {
      return "Start the installed server and connect to its workspaces."
    }
    if actions.contains(.upgradeStopped) { return "Upgrade the stopped server and start it." }
    if actions.contains(where: \.interrupts) {
      let impact =
        terminals.map {
          $0 == 0
            ? "No terminals are running."
            : "Restarting ends \($0) running terminal\($0 == 1 ? "" : "s")."
        } ?? "The terminal count is unknown. Restarting ends all running terminals."
      if actions.contains(.takeover) {
        return "Replace the detected Jam server and preserve its saved workspace layout. " + impact
      }
      if actions.contains(.recover) { return "Finish the interrupted server operation. " + impact }
      return impact
    }
    return "Connect to the existing workspaces and live terminals."
  }
}

struct RemoteForm: View {
  let remote: RemoteMachine?
  let inspecting: Bool
  @EnvironmentObject var store: Store
  @Environment(\.dismiss) var dismiss
  @State private var name: String
  @State private var destination: String
  @State private var id: String
  @State private var busy = false
  @State private var applying = false
  @State private var review = false
  @State private var error = ""
  @State private var snapshot = ""
  @State private var os: MachineOS?
  @State private var result: MachineInspection?
  @State private var generation = 0

  init(remote: RemoteMachine? = nil, inspecting: Bool = false) {
    self.remote = remote
    self.inspecting = inspecting
    _name = State(initialValue: remote?.name ?? "")
    _destination = State(initialValue: remote?.destination ?? "")
    _id = State(initialValue: remote?.id ?? UUID().uuidString.lowercased())
  }
  private var renaming: Bool { remote != nil && !inspecting }
  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      Text(
        renaming
          ? "Edit Machine" : inspecting ? "Server Details" : review ? "Add machine?" : "Add Machine"
      ).font(.headline)
      if review {
        HStack(spacing: 14) {
          MachineIcon(os: os, size: 42)
          VStack(alignment: .leading) {
            Text(name).font(.title3.bold())
            Text(destination).foregroundStyle(.secondary)
          }
        }
        if let result, let os {
          Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 6) {
            fact("System", "\(os.system) (\(os.arch))")
            fact("Jam server", result.serverStatus)
            if let version = result.serverVersion { fact("Version", version) }
            if let path = result.identity?.executable, result.actions.contains(.takeover) {
              fact("Replacing", path)
            }
            fact("Your client", result.clientVersion)
            if result.actions.contains(where: {
              [.upgrade, .upgradeStopped, .install, .takeover].contains($0)
            }), let version = result.availableVersion {
              fact("Available", result.versionLabel(version, build: result.availableBuild))
            }
            if let workspaces = result.workspaces { fact("Workspaces", String(workspaces)) }
            if let terminals = result.terminals { fact("Running terminals", String(terminals)) }
          }
          if let explanation = result.explanation {
            Text(explanation).fixedSize(horizontal: false, vertical: true)
          }
        }
      } else {
        TextField("Name", text: $name)
        if renaming {
          VStack(alignment: .leading, spacing: 4) {
            Text("SSH destination").font(.caption).foregroundStyle(.secondary)
            Text(destination).font(.body.monospaced()).textSelection(.enabled)
          }
        } else {
          TextField("SSH destination, e.g. dev@dev-server", text: $destination)
        }
      }
      if !error.isEmpty { ErrorNotice(message: error) }
      if busy {
        ProgressView(applying ? "Applying server action…" : "Inspecting machine…").controlSize(
          .small)
      }
      HStack {
        if review && !inspecting {
          Button("Back") {
            generation += 1
            review = false
            busy = false
            error = ""
            result = nil
          }.disabled(applying)
        }
        Spacer()
        Button("Cancel") {
          generation += 1
          dismiss()
        }.keyboardShortcut(
          result?.actions.first?.interrupts == true ? .defaultAction : .cancelAction
        ).disabled(applying)
        if !review {
          Button(renaming ? "Save" : "Continue") {
            if renaming { run("rename") } else { inspect() }
          }
          .keyboardShortcut(.defaultAction).disabled(
            busy || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
              || destination.isEmpty)
        } else if !busy {
          if let actions = result?.actions, !actions.isEmpty {
            ForEach(Array(actions.reversed()), id: \.self) { action in
              Button(action.title, role: action.interrupts ? .destructive : nil) {
                if action == .updateClient {
                  dismiss()
                  if let minimum = result?.minimumVersion {
                    store.appUpgrade.requireClientUpgrade(
                      endpoint: id, minimum: minimum, manual: true)
                  } else {
                    store.appUpgrade.check()
                  }
                } else {
                  run("apply_machine", choice: action)
                }
              }.modifier(ServerActionStyle(interrupts: action.interrupts)).keyboardShortcut(
                action == actions.first && !action.interrupts ? .defaultAction : nil)
            }
          } else {
            Button("Retry") { inspect() }
          }
        }
      }
    }.padding(24).frame(width: review ? 530 : 420)
      .interactiveDismissDisabled(applying)
      .onAppear { if inspecting && !review { inspect() } }
      .onExitCommand {
        if !applying {
          generation += 1
          dismiss()
        }
      }
      .onDisappear { generation += 1 }
  }
  private func fact(_ label: String, _ value: String) -> some View {
    GridRow {
      Text(label).foregroundStyle(.secondary)
      Text(value).textSelection(.enabled)
    }
  }
  private func inspect() {
    review = true
    os = nil
    result = nil
    run("inspect_machine")
  }

  private func run(_ action: String, choice: MachineChoice? = nil) {
    generation += 1
    let current = generation
    applying = action == "apply_machine"
    busy = true
    error = ""
    let command = [
      "action": action, "id": id, "name": name, "destination": destination,
      "inspection": snapshot, "choice": choice?.rawValue ?? "",
      "askpass": Bundle.main.executableURL?.path ?? "",
      "artifacts": Bundle.main.bundleURL.appendingPathComponent("Contents/Resources/remote").path,
    ]
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = remoteCommand(command)
      DispatchQueue.main.async {
        guard generation == current else { return }
        busy = false
        applying = false
        if let message = reply["error"] as? String {
          error = message
          result = nil
        } else if action == "inspect_machine" || reply["changed"] != nil {
          do {
            let data = try JSONSerialization.data(withJSONObject: reply["changed"] ?? reply)
            if reply["changed"] != nil {
              error =
                reply["notice"] as? String
                ?? "The machine or its sessions changed. Review these details before continuing."
            }
            result = try MachineInspection.decode(data)
            os = try JSONDecoder().decode(MachineOS.self, from: data)
            snapshot = String(decoding: data, as: UTF8.self)
          } catch { self.error = "Could not read the inspection. \(error.localizedDescription)" }
        } else {
          store.reloadRemotes()
          if let saved = reply["id"] as? String {
            store.pausedRemotes.remove(saved)
            store.serverStatuses.removeValue(forKey: saved)
            store.serverActionErrors.removeValue(forKey: saved)
            store.remoteNext[saved] = .distantPast
            if let persistent = reply["persistent"] as? Bool {
              store.remotePersistence[saved] = persistent
            }
            store.refreshRemotes()
          }
          dismiss()
        }
      }
    }
  }
}
