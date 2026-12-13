import AppKit
import SwiftUI

extension TerminalSwitchTests {
  static func checkShortcutFields() throws {
    struct Scenario: Decodable {
      struct Command: Decodable {
        let key: String
        let title: String
        let chord: String
      }
      let id: String
      let commands: [Command]
    }

    let source = URL(fileURLWithPath: "e2e/shortcut-states.json")
    let cases = try JSONDecoder().decode([Scenario].self, from: Data(contentsOf: source))
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 300, height: 50),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.orderFront(nil)
    defer { window.orderOut(nil) }

    func editor(_ view: NSView) -> NSTextField? {
      if let field = view as? NSTextField, field.isEditable { return field }
      return view.subviews.lazy.compactMap(editor).first
    }

    for scenario in cases {
      var draft = SettingsDraft()
      try wait("load shortcuts") { draft.loaded }
      for clear in [false, true] {
        for item in scenario.commands {
          let command = JamCommand.all.first { $0.title == item.title }!
          assert(command.id == item.key)
          let field = ShortcutField(command: command, draft: draft)
          let host = NSHostingView(rootView: field)
          window.contentView = host
          host.layoutSubtreeIfNeeded()
          try wait("shortcut field for \(item.title)") { editor(host) != nil }
          if clear { assert(editor(host)?.stringValue == item.chord) }
          field.value.wrappedValue = clear ? "" : item.chord
          try wait("edited \(item.title)") {
            editor(host)?.stringValue == (clear ? "" : item.chord)
          }
        }
        var saved = false
        draft.save { saved = true }
        try wait("save shortcuts") { saved }
        draft = SettingsDraft()
        try wait("reload shortcuts") { draft.loaded }
        for item in scenario.commands {
          let expected = clear ? [] : [item.chord]
          assert(draft.config.bindings[item.key] == expected)
          let command = JamCommand.all.first { $0.id == item.key }!
          let field = ShortcutField(command: command, draft: draft)
          assert(field.value.wrappedValue == expected.joined(separator: ", "))
        }
      }
      print("Passed \(scenario.id)")
    }
  }
}
