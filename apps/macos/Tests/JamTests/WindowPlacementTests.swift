import AppKit

struct WindowPlacementTests {
  static func run() throws {
    let area = CGRect(x: -1920, y: 80, width: 1920, height: 1000)
    let frame = CGRect(x: -1500, y: 200, width: 1080, height: 760)
    var saved = WindowPlacement(
      display: "external", frame: frame, visible: area, zoomed: true, fullScreen: true)
    let minimum = CGSize(width: 800, height: 520)
    assert(saved.restoredFrame(in: area, minimum: minimum) == frame)
    let smaller = CGRect(x: 0, y: 23, width: 1280, height: 800)
    assert(
      saved.restoredFrame(in: smaller, minimum: minimum)
        == CGRect(x: 100, y: 43, width: 1080, height: 760))
    let encoded = try JSONEncoder().encode(saved)
    let copy = try JSONDecoder().decode(WindowPlacement.self, from: encoded)
    assert(copy.fullScreen && copy.zoomed && copy.display == "external")
    saved.frame = CGRect(x: 2500, y: -300, width: 1600, height: 1200)
    assert(saved.restoredFrame(in: smaller, minimum: minimum) == smaller)
    saved.frame = CGRect(x: -3000, y: 0, width: 12, height: 10)
    assert(
      saved.restoredFrame(in: smaller, minimum: minimum)
        == CGRect(origin: smaller.origin, size: minimum))
    saved.visible = .zero
    assert(saved.restoredFrame(in: smaller, minimum: minimum) == nil)
  }
}
