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
  @Environment(\.jamTheme) private var theme
  @State private var showsSteps = false

  static let minimumPaneWidth: CGFloat = 360
  var average: Double {
    guard !steps.isEmpty else { return 0 }
    return Double(steps.reduce(0) { $0 + $1.percent }) / Double(steps.count)
  }

  var body: some View {
    if steps.count > 1 {
      Button {
        showsSteps = true
      } label: {
        ProgressTrack(percent: average).frame(width: 64, height: 24)
          .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel("Task progress")
      .accessibilityValue("\(Int(average.rounded())) percent across \(steps.count) steps")
      .help("Show task progress")
      .popover(isPresented: $showsSteps, arrowEdge: .bottom) {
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
          .presentationBackground(Color(nsColor: theme.menuBackground))
      }
    } else if let step = steps.first {
      HStack(spacing: 6) {
        Text(step.label).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
          .frame(maxWidth: 90, alignment: .trailing)
        ProgressTrack(percent: Double(step.percent)).frame(width: 64, height: 24)
      }
      .accessibilityRepresentation { step.accessibilityProgress }
    }
  }
}

private struct ProgressTrack: View {
  let percent: Double
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.jamTheme) private var theme
  var body: some View {
    GeometryReader { geometry in
      ZStack(alignment: .leading) {
        Capsule().fill(Color.primary.opacity(0.20))
        Capsule().fill(Color(nsColor: theme.usageFill(percent: 0))).frame(
          width: geometry.size.width * percent / 100
        )
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: percent)
      }.frame(height: 5).frame(maxHeight: .infinity)
    }
  }
}
