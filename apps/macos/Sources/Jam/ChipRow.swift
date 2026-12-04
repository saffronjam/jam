import SwiftUI

struct PositionedChip<Item: Identifiable>: Identifiable {
  var id: Item.ID { item.id }
  let item: Item
  var x: CGFloat
  var width: CGFloat
  var opacity: Double = 1
  var retiring = false
}

/// The row, its viewport and its controls use the same positions on each frame.
/// A removed item keeps its slot until its opacity reaches zero.
struct ChipRow<Item: Identifiable & Equatable, Content: View>: View {
  typealias Cell = PositionedChip<Item>

  private struct Layout {
    var cells: [Cell]
    var width: CGFloat
  }

  let items: [Item]
  let spacing: CGFloat
  let width: (Item) -> CGFloat
  var enclosingWidth: ((CGFloat) -> CGFloat)? = nil
  @ViewBuilder let content: ([Cell], CGFloat) -> Content
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var displayed: [Item]?
  @State private var motion: Motion?

  private func layout(_ items: [Item]) -> Layout {
    var x: CGFloat = 0
    let cells = items.map { item in
      let w = width(item)
      defer { x += w + spacing }
      return Cell(item: item, x: x, width: w)
    }
    return Layout(cells: cells, width: max(0, x - spacing))
  }

  private struct Motion {
    let start = ProcessInfo.processInfo.systemUptime
    let sourceWidth: CGFloat
    let origins: [Item.ID: Cell]
    let outgoing: [Cell]
    var fadeDuration: Double { outgoing.isEmpty ? 0 : 0.12 }
    var duration: Double { fadeDuration + WorkspaceFinder.motionDuration }

    init(from source: Layout, to target: Layout) {
      sourceWidth = source.width
      origins = Dictionary(uniqueKeysWithValues: source.cells.map { ($0.id, $0) })
      let ids = Set(target.cells.map(\.id))
      outgoing = source.cells.filter { !ids.contains($0.id) && $0.opacity > 0 }
    }

    func frame(to target: Layout, at now: TimeInterval) -> Layout {
      let elapsed = max(0, now - start)
      let slide = WorkspaceFinder.motionCurve.value(
        at: min(1, max(0, (elapsed - fadeDuration) / WorkspaceFinder.motionDuration)))
      func move(_ from: CGFloat, _ to: CGFloat) -> CGFloat { from + (to - from) * slide }
      var cells = target.cells.map { destination in
        var cell = destination
        let origin = origins[cell.id]
        cell.x = move(origin?.x ?? cell.x, cell.x)
        cell.width = move(origin?.width ?? cell.width, cell.width)
        cell.opacity = move(origin?.opacity ?? 0, 1)
        return cell
      }
      if elapsed < fadeDuration {
        let opacity = 1 - UnitCurve.easeInOut.value(at: elapsed / fadeDuration)
        cells += outgoing.map {
          var cell = $0
          cell.retiring = true
          cell.opacity *= opacity
          return cell
        }
      }
      return Layout(cells: cells, width: move(sourceWidth, target.width))
    }
  }

  var body: some View {
    let target = layout(displayed ?? items)
    TimelineView(.animation(paused: motion == nil)) { _ in
      let frame = motion?.frame(to: target, at: ProcessInfo.processInfo.systemUptime) ?? target
      content(frame.cells, frame.width)
    }
    // A native toolbar measures and centers its host independently of SwiftUI.
    // Allocate both endpoints once and keep the animated row at the leading edge.
    .frame(
      width: enclosingWidth?(max(layout(items).width, target.width, motion?.sourceWidth ?? 0)),
      alignment: .leading
    )
    .onChange(of: items, initial: true) { _, next in
      let destination = layout(next)
      if !reduceMotion && displayed != nil
        && (target.cells.map(\.id) != destination.cells.map(\.id)
          || target.cells.map(\.width) != destination.cells.map(\.width))
      {
        let source = motion?.frame(to: target, at: ProcessInfo.processInfo.systemUptime) ?? target
        motion = Motion(from: source, to: destination)
      }
      displayed = next
    }
    .onChange(of: reduceMotion) { if reduceMotion { motion = nil } }
    .task(id: motion?.start) {
      guard let motion else { return }
      do {
        try await Task.sleep(for: .seconds(motion.duration))
        if self.motion?.start == motion.start { self.motion = nil }
      } catch {}
    }
  }
}

extension View {
  func chipPosition<Item>(_ cell: PositionedChip<Item>, height: CGFloat) -> some View {
    frame(width: cell.width, height: height)
      .opacity(cell.opacity)
      .disabled(cell.retiring)
      .allowsHitTesting(!cell.retiring)
      .accessibilityHidden(cell.retiring)
      .offset(x: cell.x)
  }
}
