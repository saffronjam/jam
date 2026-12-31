import AppKit

/// The text stays selectable verbatim. Paint only the first fragment of each
/// visible logical line, so wrapping never introduces another number.
final class SourceTextView: NSTextView {
  private var starts = [0]
  private(set) var firstLine: Int?
  var guides: [Int: UInt64] = [:] { didSet { needsDisplay = true } }
  private var margin: CGFloat = 52

  func setSize(_ size: Int, wide: Bool) {
    let width: CGFloat = wide ? 64 : 52
    margin = width
    font = .monospacedSystemFont(ofSize: CGFloat(size), weight: .regular)
    let paragraph = NSMutableParagraphStyle()
    paragraph.firstLineHeadIndent = margin - textContainerInset.width
    paragraph.headIndent = paragraph.firstLineHeadIndent
    paragraph.lineSpacing = 3
    defaultParagraphStyle = paragraph
    textStorage?.addAttribute(
      .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: string.utf16.count))
    needsDisplay = true
  }

  func indexLines(from number: Int?) {
    firstLine = number
    starts = [0]
    for (index, unit) in string.utf16.enumerated() where unit == 10 {
      starts.append(index + 1)
    }
    needsDisplay = true
  }

  private func lineIndex(_ offset: Int) -> Int? {
    var lo = 0
    var hi = starts.count
    while lo < hi {
      let mid = (lo + hi) / 2
      if starts[mid] < offset { lo = mid + 1 } else { hi = mid }
    }
    return lo < starts.count && starts[lo] == offset ? lo : nil
  }

  override func draw(_ dirtyRect: NSRect) {
    super.draw(dirtyRect)
    guard let layout = layoutManager, let container = textContainer, let font, let ink = textColor
    else { return }
    let origin = textContainerOrigin
    let edge = margin - 13
    ink.withAlphaComponent(0.1).setFill()
    let divider = NSRect(x: edge, y: dirtyRect.minY, width: 1, height: dirtyRect.height)
    NSBezierPath(rect: divider).fill()
    let clip = dirtyRect.offsetBy(dx: -origin.x, dy: -origin.y)
    let glyphs = layout.glyphRange(forBoundingRect: clip, in: container)
    let space = (" " as NSString).size(withAttributes: [.font: font]).width
    layout.enumerateLineFragments(forGlyphRange: glyphs) { [self] box, _, _, range, _ in
      let start = layout.characterIndexForGlyph(at: range.location)
      guard let index = lineIndex(start) else { return }
      let top = box.minY + origin.y
      if let firstLine {
        let label = String(firstLine + index) as NSString
        let size = min(12, (edge - 6) / (CGFloat(label.length) * 0.62))
        let attributes: [NSAttributedString.Key: Any] = [
          .font: NSFont.monospacedDigitSystemFont(ofSize: size, weight: .regular),
          .foregroundColor: ink.withAlphaComponent(0.54),
        ]
        let bounds = label.size(withAttributes: attributes)
        label.draw(
          at: NSPoint(
            x: max(2, edge - 10 - bounds.width), y: top + (box.height - bounds.height) / 2),
          withAttributes: attributes)
      }
      var mask = guides[start] ?? 0
      ink.withAlphaComponent(0.14).setFill()
      while mask != 0 {
        let column = mask.trailingZeroBitCount
        mask &= mask - 1
        let x: CGFloat
        if column < range.length {
          x = origin.x + box.minX + layout.location(forGlyphAt: range.location + column).x
        } else {
          // A blank line can carry the guides shared by the lines on both sides.
          x = margin + CGFloat(column) * space
        }
        NSBezierPath(rect: NSRect(x: x.rounded() + 1, y: top, width: 1, height: box.height)).fill()
      }
    }
  }
}
