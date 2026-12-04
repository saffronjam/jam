import AppKit

struct JamThemeTests {
  static func run() throws {
    func luminance(_ color: NSColor) -> CGFloat {
      let rgb = color.usingColorSpace(.sRGB)!
      func linear(_ channel: CGFloat) -> CGFloat {
        channel <= 0.04045 ? channel / 12.92 : pow((channel + 0.055) / 1.055, 2.4)
      }
      return 0.2126 * linear(rgb.redComponent) + 0.7152 * linear(rgb.greenComponent)
        + 0.0722 * linear(rgb.blueComponent)
    }
    func contrast(_ a: NSColor, _ b: NSColor) -> CGFloat {
      let x = luminance(a)
      let y = luminance(b)
      return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }

    for appearance in [NSAppearance.Name.darkAqua, .aqua] {
      NSAppearance(named: appearance)!.performAsCurrentDrawingAppearance {
        for theme in [JamTheme.nightOwl, .afterglow] {
          for surface in [theme.terminalBackground, theme.background, theme.menuBackground] {
            assert(contrast(theme.foreground, surface) >= 4.5)
            assert(contrast(theme.accent, surface) >= 4.5)
          }
          assert(contrast(.white, theme.selectionFill) >= 4.5)
          assert(contrast(.white, theme.segmentFill) >= 4.5)
        }
        let owl = JamTheme.nightOwl
        for color in [
          owl.terminalBackground, owl.background, owl.menuBackground, owl.accent,
          owl.selectionFill, owl.foreground,
        ] {
          let rgb = color.usingColorSpace(.sRGB)!
          assert(rgb.redComponent == rgb.greenComponent && rgb.greenComponent == rgb.blueComponent)
        }
        if appearance == .darkAqua {
          assert(
            luminance(owl.terminalBackground) < luminance(JamTheme.midnight.terminalBackground))
          assert(luminance(owl.background) < luminance(JamTheme.midnight.background))
        }
      }
    }
    print("Night Owl and Afterglow pass text and control contrast in light and dark appearances.")
  }
}
