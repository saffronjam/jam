import SwiftUI

struct PaneProgressStep: Equatable {
  let label: String
  let percent: Int

  init?(record: [String: Any]) {
    guard let label = record["label"] as? String, !label.isEmpty,
      let percent = record["percent"] as? Int, (0...100).contains(percent)
    else { return nil }
    self.label = label
    self.percent = percent
  }
  var accessibilityProgress: some View {
    ProgressView(value: Double(percent), total: 100)
      .accessibilityLabel(label)
      .accessibilityValue("\(percent) percent")
  }
}

struct PaneProgress: View {
  let steps: [PaneProgressStep]
  var preview: UIDebugControls? = nil
  @Environment(\.jamTheme) private var theme
  @State private var showsSteps = false

  static let minimumPaneWidth: CGFloat = 404
  var average: Double {
    guard !steps.isEmpty else { return 0 }
    return Double(steps.reduce(0) { $0 + $1.percent }) / Double(steps.count)
  }

  @State private var hovered = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    if !steps.isEmpty {
      HStack(spacing: 4) {
        if steps.count == 1, let step = steps.first {
          Text(step.label).font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary)
            .lineLimit(1).frame(maxWidth: 90).fixedSize()
        }
        Button {
          if let preview { preview.toggle(.progress) } else { showsSteps = true }
        } label: {
          ProgressTrack(percent: average, hovered: hovered).frame(width: 128, height: 22)
            .padding(.horizontal, 5)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { inside in
          hovered = inside
          if inside { NSCursor.pointingHand.set() } else { NSCursor.arrow.set() }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovered)
        .accessibilityLabel("Task progress")
        .accessibilityValue(
          steps.count == 1
            ? "\(steps[0].label) · \(Int(average.rounded())) percent"
            : "\(Int(average.rounded())) percent across \(steps.count) steps"
        )
        .help("Show task progress")
        .popover(isPresented: $showsSteps, arrowEdge: .bottom) {
          ProgressDetails(steps: steps)
            .presentationBackground(Color(nsColor: theme.menuBackground))
        }
        .debugAnchor(preview == nil ? nil : "progress")
      }
      .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: steps.count == 1)
      .onChange(of: steps.count == 1) { showsSteps = false }
    }
  }
}

struct ProgressDetails: View {
  let steps: [PaneProgressStep]
  var body: some View {
    Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 8) {
      ForEach(steps, id: \.label) { step in
        GridRow {
          Text(step.label).font(.system(size: 12, weight: .medium)).lineLimit(1)
            .foregroundStyle(.primary).help(step.label)
            .accessibilityHidden(true)
          ProgressTrack(percent: Double(step.percent)).frame(width: 82, height: 16)
            .accessibilityRepresentation { step.accessibilityProgress }
        }
      }
    }.padding(12)
  }
}

private struct ProgressTrack: View {
  let percent: Double
  var hovered = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.jamTheme) private var theme
  var body: some View {
    GeometryReader { geometry in
      ZStack(alignment: .leading) {
        Capsule().fill(Color.primary.opacity(hovered ? 0.36 : 0.20))
        Capsule().fill(Color(nsColor: theme.usageFill(percent: 0))).frame(
          width: geometry.size.width * percent / 100
        )
        .shadow(color: Color.primary.opacity(hovered ? 0.55 : 0), radius: 3)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: percent)
      }.frame(height: 6.5).frame(maxHeight: .infinity)
    }
  }
}
