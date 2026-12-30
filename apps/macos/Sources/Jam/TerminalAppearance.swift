import AppKit
import SwiftUI

enum JamTheme: String, CaseIterable, Identifiable {
  case midnight, warm
  case nightOwl = "night-owl"
  case afterglow

  static var saved: Self {
    JamDefaults.shared.string(forKey: "theme").flatMap(Self.init) ?? .midnight
  }

  var id: String { rawValue }
  private struct Palette {
    let title: String
    let background: NSColor
    let terminal: NSColor
    let accent: NSColor
    let selection: NSColor
    let segment: NSColor
    let highlight: NSColor
    let border: NSColor
    let focusedBorder: NSColor
    var panel: NSColor? = nil
    var foreground: NSColor? = nil
  }

  private var palette: Palette {
    switch self {
    case .midnight: Self.midnightPalette
    case .warm: Self.warmPalette
    case .nightOwl: Self.nightOwlPalette
    case .afterglow: Self.afterglowPalette
    }
  }

  var title: String { palette.title }
  var background: NSColor { palette.background }
  var terminalBackground: NSColor { palette.terminal }
  var foregroundOverride: NSColor? { palette.foreground }
  var foreground: NSColor { foregroundOverride ?? .labelColor }
  var accent: NSColor { palette.accent }
  var segmentFill: NSColor { palette.segment }
  var selectionFill: NSColor { palette.selection }
  var menuBackground: NSColor { palette.panel ?? background }
  func panelFill(overlayOpacity: Double = 0.035) -> Color {
    palette.panel.map { Color(nsColor: $0) } ?? Color.primary.opacity(overlayOpacity)
  }
  var paneHeader: Color {
    Color(nsColor: accent).opacity(0.10)
  }
  func tabFill(selected: Bool, tint: NSColor?) -> NSColor {
    guard let tint else { return selected ? selectionFill : background }
    let surface = background
    return NSColor(name: nil) { appearance in
      var result = tint
      appearance.performAsCurrentDrawingAppearance {
        if selected {
          // A neutral shade keeps the chosen hue and gives white labels contrast.
          if let rgb = tint.usingColorSpace(.sRGB) {
            func linear(_ value: CGFloat) -> CGFloat {
              value <= 0.04045 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
            }
            let luminance =
              0.2126 * linear(rgb.redComponent) + 0.7152 * linear(rgb.greenComponent) + 0.0722
              * linear(rgb.blueComponent)
            let gain = min(1, pow(0.17 / max(0.001, luminance), 1 / 2.4))
            result = NSColor(
              srgbRed: rgb.redComponent * gain, green: rgb.greenComponent * gain,
              blue: rgb.blueComponent * gain, alpha: 1)
          }
        } else {
          result = surface.blended(withFraction: 0.15, of: tint) ?? tint
        }
      }
      return result
    }
  }
  var textHighlight: NSColor { palette.highlight }
  func usageFill(percent: Double) -> NSColor {
    if percent >= 100 { return self == .warm ? Self.warmLimit : Self.midnightLimit }
    if percent > 90 { return self == .warm ? Self.warmWarning : Self.midnightWarning }
    return Self.usageNormal
  }
  func paneBorder(focused: Bool) -> NSColor { focused ? palette.focusedBorder : palette.border }

  // Ordered by the semantic token classes emitted by PreviewSyntax.
  var syntaxColors: [NSColor] {
    [
      foreground, .secondaryLabelColor, accent, Self.syntaxString, Self.syntaxNumber,
      Self.syntaxFunction, Self.syntaxType,
    ]
  }
  private static let syntaxString = adaptive(dark: 0x9ecda5, light: 0x306434)
  private static let syntaxNumber = adaptive(dark: 0xe9bb83, light: 0x854c10)
  private static let syntaxFunction = adaptive(dark: 0xd0b0e8, light: 0x70409a)
  private static let syntaxType = adaptive(dark: 0x82c9cb, light: 0x21666a)

  private static let midnightPalette = Palette(
    title: "Midnight",
    background: adaptive(dark: 0x10141d, light: 0xf0f3fa),
    terminal: adaptive(dark: 0x0b0e15, light: 0xf8faff),
    accent: adaptive(dark: 0x8bb5f2, light: 0x285db1),
    selection: adaptive(dark: 0x344f76, light: 0x285db1),
    segment: adaptive(dark: 0x4c70a5, light: 0x285db1),
    highlight: adaptive(dark: 0x9ac4fa, light: 0xb6d5ff),
    border: adaptive(dark: 0x263249, light: 0xc9d3e6),
    focusedBorder: adaptive(dark: 0x435981, light: 0x6888bd))

  private static let warmPalette: Palette = {
    let accent = adaptive(dark: 0xff9b45, light: 0xa94f0a)
    let selection = adaptive(dark: 0x78421e, light: 0x934d20)
    return Palette(
      title: "Warm", background: .windowBackgroundColor, terminal: warmTerminal,
      accent: accent, selection: selection, segment: selection,
      highlight: adaptive(dark: 0xffbd81, light: 0xffcf9e),
      border: .separatorColor, focusedBorder: accent.withAlphaComponent(0.55))
  }()

  private static let nightOwlPalette = Palette(
    title: "Night Owl",
    background: adaptive(dark: 0x101010, light: 0xf2f2f2),
    terminal: adaptive(dark: 0x080808, light: 0xfcfcfc),
    accent: adaptive(dark: 0xc2c2c2, light: 0x494949),
    selection: adaptive(dark: 0x414141, light: 0x484848),
    segment: adaptive(dark: 0x505050, light: 0x555555),
    highlight: adaptive(dark: 0xc2c2c2, light: 0xd4d4d4),
    border: adaptive(dark: 0x343434, light: 0xc9c9c9),
    focusedBorder: adaptive(dark: 0x646464, light: 0x777777),
    panel: adaptive(dark: 0x1b1b1b, light: 0xe8e8e8),
    foreground: adaptive(dark: 0xf2f2f2, light: 0x242424))

  private static let afterglowPalette = Palette(
    title: "Afterglow",
    background: adaptive(dark: 0x19152a, light: 0xf1edfa),
    terminal: adaptive(dark: 0x100d1c, light: 0xfbf9ff),
    accent: adaptive(dark: 0xaea4ff, light: 0x514099),
    selection: adaptive(dark: 0x514087, light: 0x4b397e),
    segment: adaptive(dark: 0x66519b, light: 0x5c468f),
    highlight: adaptive(dark: 0xc2b7ff, light: 0xd6ceff),
    border: adaptive(dark: 0x403553, light: 0xc8bddc),
    focusedBorder: adaptive(dark: 0x806aaa, light: 0x796498),
    panel: adaptive(dark: 0x241e39, light: 0xe7dff4),
    foreground: adaptive(dark: 0xf2eeff, light: 0x28213c))

  private static let usageNormal = adaptive(dark: 0xffffff, light: 0x252830)
  private static let midnightWarning = adaptive(dark: 0xc3a03a, light: 0x866810)
  private static let midnightLimit = adaptive(dark: 0xc55258, light: 0x982f3b)
  private static let warmWarning = adaptive(dark: 0xc89b32, light: 0x896210)
  private static let warmLimit = adaptive(dark: 0xc65546, light: 0x9b3429)

  private static func adaptive(dark: UInt32, light: UInt32) -> NSColor {
    NSColor(name: nil) { appearance in
      let hex = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
      return NSColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
        green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: 1)
    }
  }

  private static let warmTerminal = NSColor(name: nil) { appearance in
    var color = NSColor.windowBackgroundColor
    appearance.performAsCurrentDrawingAppearance {
      color =
        NSColor.windowBackgroundColor.blended(withFraction: 0.12, of: .black)
        ?? .windowBackgroundColor
    }
    return color
  }
}

private enum JamThemeKey: EnvironmentKey {
  static let defaultValue = JamTheme.midnight
}

extension EnvironmentValues {
  var jamTheme: JamTheme {
    get { self[JamThemeKey.self] }
    set { self[JamThemeKey.self] = newValue }
  }
}

extension View {
  func jamTheme(_ theme: JamTheme) -> some View {
    let accent = Color(nsColor: theme.accent)
    return environment(\.jamTheme, theme)
      .foregroundColor(theme.foregroundOverride.map { Color(nsColor: $0) }).tint(accent)
      .accentColor(accent)
  }

  func jamSheet<Content: View>(
    isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping () -> Content
  ) -> some View {
    sheet(isPresented: isPresented, onDismiss: onDismiss) { content().modifier(JamSheetSurface()) }
  }

  func jamSheet<Item: Identifiable, Content: View>(
    item: Binding<Item?>, onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping (Item) -> Content
  ) -> some View {
    sheet(item: item, onDismiss: onDismiss) { item in content(item).modifier(JamSheetSurface()) }
  }
}

struct JamSheetSurface: ViewModifier {
  @Environment(\.jamTheme) private var theme

  func body(content: Content) -> some View {
    content
      .background(NativeContextMenus(theme: theme))
      .textFieldStyle(JamSheetFieldStyle())
      .overlay {
        RoundedRectangle(cornerRadius: 16, style: .continuous)
          .strokeBorder(Color.primary.opacity(0.18)).allowsHitTesting(false)
      }
      .presentationBackground(Color(nsColor: theme.background))
  }
}

/// Retain contrast when the theme uses a light accent on dark surfaces.
struct JamActionStyle: ButtonStyle {
  @Environment(\.jamTheme) private var theme
  @Environment(\.isEnabled) private var enabled

  func makeBody(configuration: Configuration) -> some View {
    let tint = configuration.role == .destructive ? NSColor.systemRed : theme.accent
    configuration.label.fontWeight(.medium).foregroundStyle(.white)
      .padding(.horizontal, 12).padding(.vertical, 5)
      .background(
        Color(nsColor: theme.tabFill(selected: true, tint: tint)),
        in: RoundedRectangle(cornerRadius: 7)
      )
      .opacity(!enabled ? 0.5 : configuration.isPressed ? 0.75 : 1)
  }
}

private struct JamSheetFieldStyle: TextFieldStyle {
  func _body(configuration: TextField<_Label>) -> some View {
    configuration.textFieldStyle(.plain).modifier(JamSheetFieldBorder())
  }
}

private struct JamSheetFieldBorder: ViewModifier {
  @FocusState private var focused: Bool

  func body(content: Content) -> some View {
    content.focused($focused)
      .padding(.horizontal, 7).padding(.vertical, 4)
      .modifier(JamFieldSurface(focused: focused))
  }
}

struct JamFieldSurface: ViewModifier {
  @Environment(\.jamTheme) private var theme
  let focused: Bool

  func body(content: Content) -> some View {
    let border = RoundedRectangle(cornerRadius: 6)
    content
      .background(Color(nsColor: theme.terminalBackground), in: border)
      .overlay {
        border.strokeBorder(
          Color(nsColor: focused ? theme.accent : theme.paneBorder(focused: false)),
          lineWidth: focused ? 2 : 1
        ).allowsHitTesting(false)
      }
  }
}

/// The unified title bar can expose the native window between SwiftUI columns.
struct WorkspaceWindowBackground: NSViewRepresentable {
  let theme: JamTheme
  @Environment(\.colorScheme) private var scheme

  final class BackgroundView: NSView {
    var theme = JamTheme.midnight
    var scheme: ColorScheme?
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      apply()
    }
    func apply() {
      window?.backgroundColor = theme.background
      window?.titlebarAppearsTransparent = true
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
  }

  func makeNSView(context: Context) -> BackgroundView { BackgroundView() }
  func updateNSView(_ view: BackgroundView, context: Context) {
    guard view.theme != theme || view.scheme != scheme else { return }
    // A window mixes SwiftUI, AppKit and Metal surfaces. Crossfade the composed
    // window once per appearance change so native-backed regions transition too.
    if view.scheme != nil, context.transaction.animation != nil,
      !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
      let layer = view.window?.contentView?.layer
    {
      let fade = CATransition()
      fade.type = .fade
      fade.duration = 0.2
      fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
      layer.add(fade, forKey: "jamAppearance")
    }
    view.theme = theme
    view.scheme = scheme
    view.apply()
  }
}
