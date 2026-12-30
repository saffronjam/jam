import AppKit
import SwiftUI

struct WorkspaceTint {
  let name: String
  let hex: String
  static let presets = [
    WorkspaceTint(name: "Red", hex: "#E46B6B"),
    WorkspaceTint(name: "Orange", hex: "#EAA45D"),
    WorkspaceTint(name: "Yellow", hex: "#D7BE68"),
    WorkspaceTint(name: "Green", hex: "#7FB88A"),
    WorkspaceTint(name: "Teal", hex: "#71B9B4"),
    WorkspaceTint(name: "Blue", hex: "#6EA1E6"),
    WorkspaceTint(name: "Purple", hex: "#B08BDB"),
    WorkspaceTint(name: "Pink", hex: "#D68CB4"),
  ]
  static func color(_ hex: String) -> NSColor? {
    guard hex.count == 7, hex.first == "#", let value = UInt32(hex.dropFirst(), radix: 16) else {
      return nil
    }
    return NSColor(
      srgbRed: CGFloat((value >> 16) & 255) / 255,
      green: CGFloat((value >> 8) & 255) / 255, blue: CGFloat(value & 255) / 255, alpha: 1)
  }
  static func hex(_ color: NSColor) -> String? {
    guard let rgb = color.usingColorSpace(.sRGB) else { return nil }
    return String(
      format: "#%02X%02X%02X", Int((rgb.redComponent * 255).rounded()),
      Int((rgb.greenComponent * 255).rounded()), Int((rgb.blueComponent * 255).rounded()))
  }
  static func swatch(_ color: NSColor?) -> NSImage {
    let image = NSImage(size: NSSize(width: 14, height: 14), flipped: false) { _ in
      let circle = NSRect(x: 2, y: 2, width: 10, height: 10)
      if let color {
        color.setFill()
        NSBezierPath(ovalIn: circle).fill()
      } else {
        NSColor.labelColor.setStroke()
        let ring = NSBezierPath(ovalIn: circle.insetBy(dx: 0.75, dy: 0.75))
        ring.lineWidth = 1.5
        ring.stroke()
      }
      return true
    }
    image.isTemplate = color == nil
    return image
  }
}

enum TintTarget {
  case sidebar(String)
  case batch(WorkspaceBatch)
  case tab(String)
}

extension Store {
  func tint(for workspace: String?) -> NSColor? {
    workspace.flatMap(workspaceTintValue).flatMap(WorkspaceTint.color)
  }
  func setTint(_ hex: String?, for workspace: String) {
    if let hex, WorkspaceTint.color(hex) == nil { return }
    if isUIPreview {
      uiDebug?.options.workspaceTints[workspace] = hex
      return
    }
    // Older servers and coordinator rows keep their desktop-local colors.
    if workspaces.contains(where: { $0.id == workspace }),
      capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: workspace)]?.contains(
        "workspace_appearance") == true
    {
      request(["TintWorkspace": ["workspace": workspace, "color": hex ?? "default"]])
    } else {
      localWorkspaceTints[workspace] = hex
    }
  }
  private func setTint(_ hex: String?, target: TintTarget) {
    switch target {
    case .sidebar(let id): setTint(hex, for: id)
    case .batch(let batch):
      guard validate(batch, for: .tint) else { return }
      for workspace in batch.members { setTint(hex, for: workspace.id) }
    case .tab(let id): request(["TintTab": ["tab": id, "color": hex ?? "default"]])
    }
  }
  func tintEntry(for target: TintTarget) -> NSMenuItem {
    let entry = NSMenuItem(title: "Tint", action: nil, keyEquivalent: "")
    let value: String?
    var mixed = false
    switch target {
    case .batch(let batch):
      let colors = Set(batch.members.map { workspaceTintValue($0.id)?.uppercased() })
      mixed = colors.count > 1
      value = mixed ? nil : (colors.first ?? nil)
    case .sidebar(let id): value = workspaceTintValue(id)
    case .tab(let id):
      value = workspaces.lazy.compactMap { $0.tabs.first { $0.id == id } }.first?.tint
      entry.isEnabled =
        !Store.layoutPlaceholder(id)
        && capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: id)]?.contains("tab_appearance")
          == true
    }
    let color = value.flatMap(WorkspaceTint.color)
    entry.image = WorkspaceTint.swatch(color)
    let menu = NSMenu(title: "Tint")
    menu.allowsContextMenuPlugIns = false
    menu.autoenablesItems = false
    entry.submenu = menu
    let reset = SidebarMenuItem(title: "Default") { self.setTint(nil, target: target) }
    reset.image = WorkspaceTint.swatch(nil)
    reset.state = color == nil && !mixed ? .on : .off
    menu.addItem(reset)
    for preset in WorkspaceTint.presets {
      let item = SidebarMenuItem(title: preset.name) { self.setTint(preset.hex, target: target) }
      item.image = WorkspaceTint.swatch(WorkspaceTint.color(preset.hex))
      item.state = value?.uppercased() == preset.hex ? .on : .off
      menu.addItem(item)
    }
    menu.addItem(.separator())
    let custom = SidebarMenuItem(title: "Custom…") { [self] in
      if self.tintPicker == nil { self.tintPicker = WorkspaceTintPicker() }
      self.tintPicker?.show(color: color) { [weak self] hex in self?.setTint(hex, target: target) }
    }
    custom.state =
      color != nil && !WorkspaceTint.presets.contains(where: { $0.hex == value?.uppercased() })
      ? .on : .off
    if custom.state == .on { custom.image = WorkspaceTint.swatch(color) }
    menu.addItem(custom)
    return entry
  }
}

final class WorkspaceTintPicker: NSObject {
  private var change: ((String) -> Void)?
  func show(color: NSColor?, change: @escaping (String) -> Void) {
    self.change = change
    let panel = NSColorPanel.shared
    panel.setTarget(nil)
    panel.color = color ?? .controlAccentColor
    panel.showsAlpha = false
    panel.isContinuous = false
    panel.setTarget(self)
    panel.setAction(#selector(changed(_:)))
    NSApp.activate()
    panel.makeKeyAndOrderFront(nil)
  }
  @objc func changed(_ panel: NSColorPanel) {
    if let hex = WorkspaceTint.hex(panel.color) { change?(hex) }
  }
}
