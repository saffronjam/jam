import SwiftUI

struct WorkspaceDirectoryLocation: Identifiable {
  let endpoint: String
  var id: String { endpoint }
}

struct WorkspaceDirectoryPicker: View {
  let endpoint: String
  @EnvironmentObject var store: Store
  @Environment(\.dismiss) private var dismiss
  @Environment(\.jamTheme) private var theme
  private enum Focus { case path, folders }
  @FocusState private var focus: Focus?
  @State private var highlighted: String?
  @State private var hovered: String?
  @State private var path = "~"
  @State private var directory: String?
  @State private var directories: [String] = []
  @State private var busy = false
  @State private var error = ""
  @State private var generation = UUID()
  @State private var showHidden = false

  private func browse(_ requested: String, open: Bool = false) {
    let token = UUID()
    generation = token
    path = requested
    error = ""
    busy = true
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = rpc(["Directory": ["path": requested]], endpoint: endpoint)
      DispatchQueue.main.async {
        guard generation == token else { return }
        busy = false
        guard path == requested else { return }
        guard let value = reply["Directory"] as? [String: Any],
          let resolved = value["path"] as? String, let children = value["directories"] as? [String]
        else {
          error = reply["error"] as? String ?? "Could not read the folder."
          return
        }
        highlighted = nil
        hovered = nil
        directory = resolved
        path = resolved
        directories = children
        if open {
          store.beginCreation(.open(resolved), endpoint: endpoint)
          dismiss()
        }
      }
    }
  }

  private var folders: [String] {
    directories.filter { showHidden || !$0.hasPrefix(".") }
  }

  private func enter(_ name: String) {
    guard let directory else { return }
    focus = .folders
    browse((directory as NSString).appendingPathComponent(name))
  }

  private func move(_ step: Int, in names: [String], scroll: ScrollViewProxy) -> KeyPress.Result {
    guard !names.isEmpty else { return .ignored }
    let index =
      highlighted.flatMap { names.firstIndex(of: $0) }
      .map { min(names.count - 1, max(0, $0 + step)) } ?? (step > 0 ? 0 : names.count - 1)
    highlighted = names[index]
    scroll.scrollTo(names[index])
    return .handled
  }

  private var folderList: some View {
    let names = folders
    let shape = RoundedRectangle(cornerRadius: 8)
    return ScrollViewReader { scroll in
      ScrollView {
        LazyVStack(spacing: 1) {
          ForEach(names, id: \.self) { name in
            let selected = highlighted == name && focus == .folders
            Button {
              enter(name)
            } label: {
              HStack(spacing: 10) {
                Image(systemName: "folder").foregroundStyle(Color(nsColor: theme.accent))
                  .frame(width: 18)
                Text(name).lineLimit(1).truncationMode(.middle)
                Spacer()
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold))
                  .foregroundStyle(.secondary)
              }
              .padding(.horizontal, 10).frame(height: 32)
              .contentShape(Rectangle())
              .background(
                selected
                  ? Color(nsColor: theme.selectionFill).opacity(0.65)
                  : hovered == name ? Color(nsColor: theme.accent).opacity(0.10) : .clear,
                in: RoundedRectangle(cornerRadius: 5))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(name).accessibilityHint("Browse folder")
            .onHover { inside in
              if inside { hovered = name } else if hovered == name { hovered = nil }
            }
          }
        }.padding(5)
      }
      .background(Color(nsColor: theme.terminalBackground), in: shape)
      .clipShape(shape)
      .focusable().focused($focus, equals: .folders).focusEffectDisabled()
      .overlay {
        shape.strokeBorder(
          Color(nsColor: theme.paneBorder(focused: focus == .folders)), lineWidth: 1
        )
        .allowsHitTesting(false)
      }
      .overlay {
        if names.isEmpty && error.isEmpty {
          if busy {
            ProgressView().controlSize(.small)
          } else {
            Text(directories.isEmpty ? "No folders here" : "No visible folders").foregroundStyle(
              .secondary)
          }
        }
      }
      .onChange(of: directory) { _, _ in
        if let first = names.first { scroll.scrollTo(first, anchor: .top) }
      }
      .onKeyPress(.downArrow) { move(1, in: names, scroll: scroll) }
      .onKeyPress(.upArrow) { move(-1, in: names, scroll: scroll) }
      .onKeyPress(keys: [.rightArrow, .return]) { _ in
        guard let highlighted, names.contains(highlighted) else { return .ignored }
        enter(highlighted)
        return .handled
      }
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text(endpoint.isEmpty ? "Open Workspace" : "Open Remote Workspace").font(.headline)
        Spacer()
        if let remote = store.remotes.first(where: { $0.id == endpoint }) {
          HStack(spacing: 5) {
            MachineIcon(os: remote.os, size: 14)
            Text(remote.name).lineLimit(1).truncationMode(.middle)
          }.font(.caption).foregroundStyle(.secondary)
        }
      }
      HStack(spacing: 8) {
        Button {
          if let directory { browse((directory as NSString).deletingLastPathComponent) }
        } label: {
          Image(systemName: "arrow.up").frame(width: 18)
        }.help("Parent folder").accessibilityLabel("Parent folder")
          .disabled(directory == nil || directory == "/").keyboardShortcut(
            .upArrow, modifiers: .command)
        TextField("Folder path", text: $path)
          .focused($focus, equals: .path).onSubmit { browse(path) }
        Button("Go") { browse(path) }.disabled(path.isEmpty)
      }
      folderList
      if !error.isEmpty { ErrorNotice(message: error) }
      HStack {
        Toggle("Show hidden folders", isOn: $showHidden).toggleStyle(.checkbox)
          .font(.caption).foregroundStyle(.secondary)
          .keyboardShortcut(".", modifiers: [.command, .shift])
        if busy && !directories.isEmpty { ProgressView().controlSize(.small) }
        Spacer()
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Open Workspace") { browse(path, open: true) }
          .disabled(busy || path.isEmpty).keyboardShortcut(.defaultAction)
      }
    }
    .padding(24).frame(width: 540, height: 448)
    .onAppear { browse(path) }
    .onDisappear { generation = UUID() }
    .onKeyPress(keys: ["g", "G"]) { key in
      guard key.modifiers == [.command, .shift] else { return .ignored }
      focus = .path
      return .handled
    }
    .dropDestination(for: URL.self) { urls, _ in
      guard endpoint.isEmpty, let url = urls.first, url.isFileURL else { return false }
      browse(url.path)
      return true
    }
  }
}
