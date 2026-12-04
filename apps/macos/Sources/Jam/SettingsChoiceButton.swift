import SwiftUI

struct SettingsChoiceButton: View {
  struct Option: Identifiable {
    let id: String
    let name: String
    var detail: String? = nil
    var enabled = true
  }

  let label: String
  @Binding var selection: String
  let options: [Option]
  let showsValue: Bool
  @Environment(\.jamTheme) private var theme
  @State private var presented = false
  @State private var hovered: String?
  @FocusState private var focused: String?

  init(label: String, selection: Binding<String>, options: [Option], showsValue: Bool = false) {
    self.label = label
    self._selection = selection
    self.options = options
    self.showsValue = showsValue
  }

  private var available: [Option] { options.filter(\.enabled) }
  private var selectedName: String {
    options.first { $0.id == selection }?.name ?? selection
  }

  var body: some View {
    Button {
      presented.toggle()
    } label: {
      HStack(spacing: 6) {
        if showsValue { Text(selectedName).lineLimit(1) }
        Image(systemName: "chevron.down").font(.caption.weight(.medium))
      }.padding(.horizontal, 7).frame(minWidth: 24, minHeight: 24)
        .foregroundStyle(Color(nsColor: theme.accent))
        .background(Color(nsColor: theme.terminalBackground), in: RoundedRectangle(cornerRadius: 6))
        .contentShape(Rectangle())
    }.buttonStyle(.plain)
      .accessibilityLabel(label).accessibilityValue(selectedName).help(label)
      .popover(isPresented: $presented, arrowEdge: .bottom) {
        ScrollViewReader { reader in
          ScrollView {
            VStack(spacing: 0) {
              ForEach(options) { option in
                Button {
                  selection = option.id
                  presented = false
                } label: {
                  HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                      Text(option.name).font(.system(size: 12, weight: .medium))
                      if let detail = option.detail {
                        Text(detail).font(.system(size: 10, design: .monospaced))
                          .foregroundStyle(.secondary)
                      }
                    }.lineLimit(1)
                    Spacer(minLength: 0)
                    if selection == option.id {
                      Image(systemName: "checkmark").foregroundStyle(Color(nsColor: theme.accent))
                    }
                  }.padding(.horizontal, 8).frame(height: option.detail == nil ? 28 : 40)
                    .background(
                      Color(nsColor: theme.accent)
                        .opacity(focused == option.id || hovered == option.id ? 0.13 : 0),
                      in: RoundedRectangle(cornerRadius: 5)
                    )
                    .contentShape(Rectangle())
                }.disabled(!option.enabled).buttonStyle(.plain).focused($focused, equals: option.id)
                  .accessibilityAddTraits(selection == option.id ? .isSelected : [])
                  .onHover { inside in
                    if inside { hovered = option.id } else if hovered == option.id { hovered = nil }
                  }
              }
            }
          }.scrollBounceBehavior(.basedOnSize)
            .onAppear {
              hovered = nil
              focused = available.first { $0.id == selection }?.id ?? available.first?.id
            }
            .onChange(of: focused, initial: true) { _, id in
              if let id { reader.scrollTo(id) }
            }
            .onMoveCommand { direction in
              guard let index = available.firstIndex(where: { $0.id == focused }) else { return }
              if direction == .up { focused = available[max(0, index - 1)].id }
              if direction == .down { focused = available[min(available.count - 1, index + 1)].id }
            }
            .onKeyPress(.return) {
              guard let focused else { return .ignored }
              selection = focused
              presented = false
              return .handled
            }
        }.frame(width: showsValue ? 180 : 260)
          .frame(
            height: min(320, options.reduce(CGFloat.zero) { $0 + ($1.detail == nil ? 28 : 40) })
          )
          .padding(6)
          .background(Color(nsColor: theme.menuBackground))
          .presentationBackground(Color(nsColor: theme.menuBackground))
          .onExitCommand { presented = false }
      }
  }
}
