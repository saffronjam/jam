import SwiftUI

struct WorkspaceChanges: Identifiable {
  let id: String
  let name: String

  func list() throws -> [String] {
    let machine = WorkspaceSelection.endpoint(of: id)
    guard let capabilities = rpc("Capabilities", endpoint: machine)["Capabilities"] as? [String],
      capabilities.contains("git_changes")
    else { throw PreviewFailure("Update this machine’s Jam server to view workspace changes.") }
    let reply = rpc(["GitChanges": ["workspace": id]])
    guard let files = reply["GitChanges"] as? [String] else {
      throw PreviewFailure(reply["error"] as? String ?? "Could not load changed files.")
    }
    return files
  }

  func comparison(_ path: String) throws -> GitComparison {
    let reply = rpc(["GitChanges": ["workspace": id, "path": path]])
    guard let pair = reply["GitComparison"] as? [String: String],
      let old = pair["original"].flatMap({ Data(base64Encoded: $0) }),
      let new = pair["working"].flatMap({ Data(base64Encoded: $0) }),
      let original = String(data: old, encoding: .utf8),
      let working = String(data: new, encoding: .utf8)
    else { throw PreviewFailure(reply["error"] as? String ?? "Could not compare files.") }
    return GitComparison(original: original, working: working)
  }
}

struct WorkspaceChangesView: View {
  @ObservedObject var store: Store
  let changes: WorkspaceChanges
  @StateObject private var finder = PreviewFinder()
  @State private var files: [String]?
  @State private var selected: String?
  @State private var filter = ""
  @State private var listingError: String?
  @State private var comparisonError: String?
  @State private var document: GitComparison?
  @FocusState private var filtering: Bool

  var body: some View {
    let matches = (files ?? []).filter {
      filter.isEmpty || $0.localizedCaseInsensitiveContains(filter)
    }
    HSplitView {
      VStack(spacing: 0) {
        HStack(spacing: 5) {
          Text("Changes in").foregroundStyle(.secondary).fixedSize()
          Text(changes.name).font(.system(size: 14, weight: .semibold)).help(changes.name)
        }
        .lineLimit(1).padding(.horizontal, 12)
        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
        Divider()
        HStack(spacing: 5) {
          Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
          TextField("Filter files…", text: $filter)
            .accessibilityLabel("Filter files").focused($filtering)
        }.padding(8)
        List(matches, id: \.self, selection: $selected) { path in
          let file = path as NSString
          VStack(alignment: .leading, spacing: 2) {
            Text(file.lastPathComponent)
            if !file.deletingLastPathComponent.isEmpty {
              Text(file.deletingLastPathComponent).font(.caption).foregroundStyle(.secondary)
            }
          }.lineLimit(1).truncationMode(.middle).help(path)
        }.listStyle(.sidebar).scrollContentBackground(.hidden)
      }.frame(minWidth: 150, idealWidth: 200, maxWidth: 210)
      VStack(spacing: 0) {
        HStack(spacing: 12) {
          Text(selected ?? "").font(.callout.monospaced()).foregroundStyle(.secondary)
            .lineLimit(1).truncationMode(.middle)
          Spacer()
          Button {
            store.workspaceChanges = nil
          } label: {
            Image(systemName: "xmark")
          }
          .buttonStyle(.plain).accessibilityLabel("Close changes")
        }.padding(.horizontal, 12).frame(height: 40)
        Divider()
        Group {
          if let error = listingError ?? comparisonError {
            Text(error).foregroundStyle(.secondary).padding()
          } else if let selected, let document {
            GitComparisonCanvas(document: document, path: selected, line: nil, theme: store.theme) {
              comparisonError = $0
            }
          } else if let files, matches.isEmpty {
            Text(files.isEmpty ? "No changes" : "No matching files").foregroundStyle(.secondary)
          } else {
            ProgressView()
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .environment(\.previewFinder, finder)
        .overlay(alignment: .topTrailing) {
          if finder.open { PreviewFindBar(finder: finder) }
        }
        .background(PreviewFocusArea(finder: finder))
        .animation(WorkspaceFinder.animation, value: finder.open)
      }
    }
    .onAppear {
      store.changesFinder = finder
      filtering = true
    }
    .onChange(of: matches) { _, names in
      if !names.contains(selected ?? "") { selected = names.first }
    }
    .onExitCommand { store.workspaceChanges = nil }
    .task {
      do {
        files = try await Task.detached(priority: .userInitiated) { [changes] in
          try changes.list()
        }.value
      } catch { listingError = error.localizedDescription }
    }
    .task(id: selected) {
      finder.close()
      comparisonError = nil
      document = nil
      guard let selected else { return }
      do {
        let comparison = try await Task.detached(priority: .userInitiated) { [changes] in
          try changes.comparison(selected)
        }.value
        if !Task.isCancelled { document = comparison }
      } catch { if !Task.isCancelled { comparisonError = error.localizedDescription } }
    }
  }
}
