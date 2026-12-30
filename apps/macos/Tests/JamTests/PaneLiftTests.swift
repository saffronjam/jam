import Foundation

struct PaneLiftTests {
  static func run() throws {
    let root = Node.split(
      false, 0.4, .leaf("left"), .split(true, 0.5, .leaf("top"), .leaf("bottom")))
    assert(root.removing("top")?.ids == ["left", "bottom"])
    assert(root.removing("left")?.ids == ["top", "bottom"])
    assert(root.removing("absent")?.ids == root.ids)
    assert(root.removing(nil)?.ids == root.ids)
    assert(Node.leaf("only").removing("only") == nil)
    let defaultDock = PreviewDock().layout(in: root, width: 900)
    assert(defaultDock.tree.ids == root.ids + [PreviewDock.pane])
    assert(PreviewDock.terminalPath([], dock: defaultDock.divider) == nil)
    assert(PreviewDock.terminalPath([false, true], dock: defaultDock.divider) == [true])
    let dock = PreviewDock(target: "top", vertical: true, before: true)
    let reverse = dock.terminalDrop("left", in: root, vertical: false, before: true)
    assert(reverse?.neighbour == "top" && reverse?.dock.placement == "Right")
    assert(reverse?.dock.target == "left")
    assert(dock.terminalDrop("top", in: root, vertical: false, before: false)?.neighbour == nil)
    assert(PreviewDock().terminalDrop("left", in: root, vertical: true, before: true) == nil)
    assert(dock.terminalDrop("missing", in: root, vertical: true, before: true) == nil)
    let nested = dock.layout(in: root, width: 900)
    assert(nested.tree.ids == ["left", PreviewDock.pane, "top", "bottom"])
    assert(nested.divider == [true, false])
    assert(PreviewDock.terminalPath([true], dock: nested.divider) == [true])
    assert(PreviewDock.terminalPath(nested.divider, dock: nested.divider) == nil)
    assert(dock.layout(in: .empty, width: 500).tree.ids == [PreviewDock.pane])
    assert(dock.layout(in: .leaf("left"), width: 500).tree.ids == [PreviewDock.pane, "left"])
    print(
      "Pane lift checks passed: collapse source split, preserve sibling order, empty tab, and cancellation baseline."
    )
  }
}
