import AppKit
import SwiftUI

struct HostedLink: Identifiable, Equatable {
  let id: String
  let name: String
  let url: URL
  let close: String?
  let closing: Bool
  let error: String?

  var canRequestClose: Bool { close != nil && (!closing || close == "agent") }

  init?(_ record: [String: Any]) {
    guard let id = record["id"] as? String, let name = record["name"] as? String,
      let source = record["url"] as? String, let url = TerminalTarget.web(URL(string: source))
    else { return nil }
    self.id = id
    self.name = name
    self.url = url
    close = record["close"] as? String
    closing = record["closing"] as? Bool ?? false
    error = record["error"] as? String
  }
}

struct PreviewLinkRename: Identifiable {
  let pane: String
  let link: HostedLink
  var id: String { link.id }
}

extension Store {
  func changePreviewLink(_ link: String, pane: String, op: String, name: String? = nil) {
    var action = ["op": op, "link": link]
    action["name"] = name
    request(["PaneLinks": ["pane": pane, "action": action] as [String: Any]])
  }

  func openPreviewLink(
    _ link: HostedLink, pane: String, copy: Bool, pasteboard: NSPasteboard = .general,
    open: @escaping (URL) -> Bool = { NSWorkspace.shared.open($0) }
  ) {
    if isUIPreview {
      return
    }
    let endpoint = WorkspaceSelection.endpoint(of: pane)
    endpointQueue(endpoint).async {
      let result = remoteCommand([
        "action": "preview_url", "id": endpoint, "pane": pane, "link": link.id,
      ])
      DispatchQueue.main.async {
        guard self.panes[pane]?.links.contains(where: { $0.id == link.id }) == true else { return }
        guard let value = result["url"] as? String, let url = TerminalTarget.web(URL(string: value))
        else {
          self.error = result["error"] as? String ?? "Could not open the preview link"
          return
        }
        if copy {
          pasteboard.clearContents()
          pasteboard.setString(value, forType: .string)
          self.quickToast = QuickToastMessage(text: "URL copied")
        } else if !open(url) {
          self.error = "Could not open the preview in your browser"
        }
      }
    }
  }
}

struct PaneLinkChips: View {
  @ObservedObject var store: Store
  let pane: Pane
  let width: CGFloat
  @State private var showOverflow = false
  @State private var hoveredLink: String?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.jamTheme) private var theme
  private func chipWidth(_ link: HostedLink) -> CGFloat {
    let font = NSFont.systemFont(ofSize: 10, weight: .medium)
    return min(130, ceil((link.name as NSString).size(withAttributes: [.font: font]).width) + 12)
  }

  var inlineCount: Int {
    let reserve: CGFloat =
      pane.progress.isEmpty || width < PaneProgress.minimumPaneWidth ? 200 : 404
    // Include the overflow button when allocating the last few points.
    var remaining = width - reserve
    for (index, link) in pane.links.enumerated() {
      let size = chipWidth(link)
      if remaining < size + (index + 1 < pane.links.count ? 36 : 0) { return index }
      remaining -= size + 4
    }
    return pane.links.count
  }
  private enum Entry: Identifiable, Equatable {
    case link(HostedLink)
    case overflow(Int)
    var id: String {
      switch self {
      case .link(let link): link.id
      case .overflow: "overflow"
      }
    }
  }

  private func entryWidth(_ entry: Entry) -> CGFloat {
    switch entry {
    case .link(let link): return chipWidth(link)
    case .overflow(let count):
      let font = NSFont.systemFont(ofSize: 10, weight: .medium)
      return ceil(("+\(count)" as NSString).size(withAttributes: [.font: font]).width) + 22
    }
  }

  // The pane controls are right-aligned. Keep the link row's leading edge anchored
  // as links are removed so the surviving links can slide left within that space.
  @State private var reservedWidth: CGFloat = 0
  @State private var lastPopulatedWidth: CGFloat = 0
  var body: some View {
    let count = inlineCount
    var entries = pane.links.prefix(count).map(Entry.link)
    if count < pane.links.count { entries.append(.overflow(pane.links.count - count)) }
    let targetWidth = max(0, entries.reduce(CGFloat(0)) { $0 + entryWidth($1) + 4 } - 4)
    return ChipRow(items: entries, spacing: 4, width: entryWidth) { cells, rowWidth in
      let footprint = max(rowWidth, reservedWidth)
      let visibleFootprint =
        entries.isEmpty && lastPopulatedWidth > 0
        ? footprint * min(1, rowWidth / lastPopulatedWidth) : footprint
      ZStack(alignment: .leading) {
        ForEach(cells) { cell in
          Group {
            switch cell.item {
            case .link(let link): chip(link, width: cell.width, retiring: cell.retiring)
            case .overflow(let total): overflowButton(total, from: count)
            }
          }
          .chipPosition(cell, height: 20)
        }
      }
      .frame(width: 0, height: 20, alignment: .leading)
      .frame(width: visibleFootprint, alignment: .leading)
      .padding(.leading, min(8, rowWidth))
    }
    .onChange(of: targetWidth) { old, new in
      if new == 0 { lastPopulatedWidth = old }
      if new < old && new > 0 { reservedWidth = max(reservedWidth, old) }
    }
    .onChange(of: pane.links.isEmpty) { if !pane.links.isEmpty { reservedWidth = 0 } }
    .onChange(of: width) { reservedWidth = 0 }
    .onChange(of: pane.progress.isEmpty) { reservedWidth = 0 }
    .onChange(of: count == pane.links.count) {
      if count == pane.links.count { showOverflow = false }
    }
    .buttonStyle(.plain)
  }

  private func overflowButton(_ total: Int, from count: Int) -> some View {
    Button {
      showOverflow.toggle()
    } label: {
      HStack(spacing: 2) {
        Text("+\(total)")
        Image(systemName: "chevron.down").font(.system(size: 8))
      }
    }
    .font(.system(size: 10, weight: .medium))
    .background {
      if showOverflow {
        Capsule().fill(Color(nsColor: theme.accent).opacity(0.2)).padding(-4)
      }
    }
    .accessibilityLabel("More preview links")
    .popover(isPresented: $showOverflow) {
      ScrollView {
        VStack(alignment: .leading, spacing: 6) {
          ForEach(pane.links.dropFirst(count)) { chip($0, width: 130) }
        }.padding(9)
      }.frame(width: 148, height: min(240, CGFloat(pane.links.count - count) * 26 + 12))
        .presentationBackground(Color(nsColor: theme.menuBackground))
    }
  }

  private func chip(_ link: HostedLink, width: CGFloat, retiring: Bool = false) -> some View {
    Button {
      store.openPreviewLink(link, pane: pane.id, copy: false)
    } label: {
      Text(link.name).lineLimit(1).truncationMode(.tail)
        .font(.system(size: 10, weight: .medium))
        .padding(.horizontal, 6).frame(width: width, height: 20)
        .foregroundStyle(Color(nsColor: theme.accent))
        .background(
          Color(nsColor: theme.accent).opacity(hoveredLink == link.id ? 0.20 : 0.13), in: Capsule()
        )
        .overlay(
          Capsule().strokeBorder(
            Color(nsColor: theme.accent).opacity(hoveredLink == link.id ? 0.65 : 0))
        )
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hoveredLink == link.id)
        .onHover { inside in
          if inside { hoveredLink = link.id } else if hoveredLink == link.id { hoveredLink = nil }
        }
    }.buttonStyle(.plain)
      .accessibilityLabel(link.name).accessibilityValue(
        link.error ?? (link.closing ? "Close requested" : link.url.absoluteString)
      )
      .help(link.error ?? (link.closing ? "Close requested" : link.url.absoluteString))
      .jamContextMenu(enabled: !retiring && !store.isUIPreview) { menu(link) }
      .accessibilityActions {
        if !store.isUIPreview {
          Button("Copy URL") { store.openPreviewLink(link, pane: pane.id, copy: true) }
          Button("Rename") { rename(link) }
          Button("Remove Chip") { store.changePreviewLink(link.id, pane: pane.id, op: "dismiss") }
          if link.canRequestClose {
            Button("Close Preview") { store.changePreviewLink(link.id, pane: pane.id, op: "close") }
          }
        }
      }
  }
  private func rename(_ link: HostedLink) {
    showOverflow = false
    store.renamingPreviewLink = PreviewLinkRename(pane: pane.id, link: link)
  }
  func menu(_ link: HostedLink) -> NSMenu {
    let menu = NSMenu()
    menu.autoenablesItems = false
    menu.addItem(
      SidebarMenuItem(title: "Copy URL") { store.openPreviewLink(link, pane: pane.id, copy: true) })
    menu.addItem(SidebarMenuItem(title: "Rename…") { rename(link) })
    menu.addItem(
      SidebarMenuItem(title: "Remove Chip") {
        store.changePreviewLink(link.id, pane: pane.id, op: "dismiss")
      })
    if link.close != nil {
      menu.addItem(.separator())
      let close = SidebarMenuItem(title: "Close Preview") {
        store.changePreviewLink(link.id, pane: pane.id, op: "close")
      }
      close.isEnabled = link.canRequestClose
      menu.addItem(close)
    }
    return menu
  }
}

struct PreviewLinkRenameSheet: View {
  @ObservedObject var store: Store
  let target: PreviewLinkRename
  @State private var name: String
  init(store: Store, target: PreviewLinkRename) {
    self.store = store
    self.target = target
    _name = State(initialValue: target.link.name)
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("Rename preview link").font(.headline)
      TextField("Name", text: $name)
      HStack {
        Spacer()
        Button("Cancel") { store.renamingPreviewLink = nil }.keyboardShortcut(.cancelAction)
        Button("Rename") {
          store.changePreviewLink(target.id, pane: target.pane, op: "rename", name: name)
          store.renamingPreviewLink = nil
        }.keyboardShortcut(.defaultAction)
          .disabled(
            name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
              || name.unicodeScalars.count > 24)
      }
    }.padding(20).frame(width: 300)
  }
}
