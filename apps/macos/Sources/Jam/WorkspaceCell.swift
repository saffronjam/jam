import AppKit

/// Rows get their bounds from the outline. Size labels inside those bounds;
/// intrinsic text widths must never enlarge the sidebar's document view.
final class WorkspaceCell: NSView {
  let nameField: NSTextField
  let titleRow = NSView()
  private let icon: NSImageView
  private let branchField: NSTextField?
  private let addedField: NSTextField?
  private let removedField: NSTextField?
  private let changesButton = NSButton(title: "", target: nil, action: nil)
  var showChanges: (() -> Void)?
  private let reviewButton: NSButton?
  private let reviewURL: URL?
  private let spinner: NSProgressIndicator?
  private let detailField: NSTextField?
  private let leadingInset: CGFloat

  init(
    name: String, branch: String?, tint: NSColor?, symbol: String, diff: GitSummary?,
    loadingLabel: String? = nil, leadingInset: CGFloat = 0, detail: String? = nil,
    image: NSImage? = nil
  ) {
    self.leadingInset = leadingInset
    reviewURL = diff?.review?.link
    reviewButton = diff?.review.flatMap { review in
      review.link == nil ? nil : NSButton(title: review.label, target: nil, action: nil)
    }
    nameField = NSTextField(labelWithString: name)
    icon = NSImageView(
      image: image ?? NSImage(systemSymbolName: symbol, accessibilityDescription: nil)!)
    spinner = loadingLabel.map { _ in NSProgressIndicator() }
    detailField = detail.map { NSTextField(labelWithString: $0) }
    branchField = branch.map { NSTextField(labelWithString: $0) }
    if let diff, diff.added > 0 || diff.removed > 0 {
      addedField = NSTextField(labelWithString: "+" + GitSummary.compact(diff.added))
      removedField = NSTextField(labelWithString: "−" + GitSummary.compact(diff.removed))
    } else {
      addedField = nil
      removedField = nil
    }
    super.init(frame: .zero)
    autoresizingMask = [.width, .height]
    wantsLayer = true
    layer?.masksToBounds = true
    icon.contentTintColor = tint ?? .secondaryLabelColor
    nameField.font = .systemFont(ofSize: 12)
    nameField.lineBreakMode = .byTruncatingTail
    addSubview(icon)
    if let spinner {
      icon.isHidden = true
      spinner.style = .spinning
      spinner.controlSize = .small
      spinner.isIndeterminate = true
      spinner.setAccessibilityLabel(loadingLabel)
      addSubview(spinner)
      spinner.startAnimation(nil)
    }
    addSubview(titleRow)
    titleRow.addSubview(nameField)
    if let detailField {
      detailField.font = .systemFont(ofSize: 10)
      detailField.textColor = .tertiaryLabelColor
      detailField.maximumNumberOfLines = 1
      detailField.usesSingleLineMode = true
      detailField.lineBreakMode = .byTruncatingTail
      titleRow.addSubview(detailField)
    }
    if let branchField {
      branchField.font = .systemFont(ofSize: 11)
      branchField.textColor = .secondaryLabelColor
      branchField.maximumNumberOfLines = 1
      branchField.usesSingleLineMode = true
      branchField.lineBreakMode = .byTruncatingTail
      addSubview(branchField)
    }
    for field in [addedField, removedField].compactMap({ $0 }) {
      field.font = .monospacedDigitSystemFont(ofSize: 10, weight: .medium)
      titleRow.addSubview(field)
    }
    if let reviewButton {
      reviewButton.isBordered = false
      reviewButton.bezelStyle = .inline
      reviewButton.font = .monospacedDigitSystemFont(ofSize: 10, weight: .medium)
      reviewButton.attributedTitle = NSAttributedString(
        string: reviewButton.title,
        attributes: [
          .font: NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .medium),
          .foregroundColor: NSColor.linkColor, .underlineStyle: NSUnderlineStyle.single.rawValue,
        ])
      reviewButton.toolTip = diff?.review?.tooltip
      reviewButton.setAccessibilityLabel(diff?.review?.tooltip)
      reviewButton.target = self
      reviewButton.action = #selector(openReview)
      titleRow.addSubview(reviewButton)
    }
    if addedField != nil {
      changesButton.isBordered = false
      changesButton.toolTip = "Show workspace changes"
      changesButton.setAccessibilityLabel("Show workspace changes")
      changesButton.target = self
      changesButton.action = #selector(openChanges)
      addSubview(changesButton)
    }
    addedField?.textColor = .systemGreen
    removedField?.textColor = .systemRed
    setAccessibilityLabel(name)
  }
  required init?(coder: NSCoder) { fatalError("unsupported") }
  @objc private func openChanges() {
    if isLive { showChanges?() }
  }
  @objc private func openReview() {
    if let reviewURL { NSWorkspace.shared.open(reviewURL) }
  }

  func updateTint(_ color: NSColor?) { icon.contentTintColor = color ?? .secondaryLabelColor }

  override func setFrameSize(_ newSize: NSSize) {
    super.setFrameSize(newSize)
    // A reused AppKit row can resize without creating another cell.
    needsLayout = true
  }

  private var isLive = true

  func setLive(_ live: Bool) {
    guard isLive != live else { return }
    isLive = live
    fadeSidebar(to: live ? 1 : 0.5)
    if let spinner {
      spinner.setAccessibilityElement(live)
      if live { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
      spinner.fadeSidebar(to: live ? 1 : 0)
      icon.isHidden = live
    }
  }

  override func layout() {
    super.layout()
    let textLeading = leadingInset + 22
    let width = max(0, bounds.width - textLeading)
    let textHeight: CGFloat = branchField == nil ? 16 : 30
    let bottom = floor((bounds.height - textHeight) / 2)
    let nameY = bottom + (branchField == nil ? 0 : 14)
    icon.frame = NSRect(
      x: leadingInset, y: floor((bounds.height - SidebarGeometry.iconSize) / 2),
      width: SidebarGeometry.iconSize, height: SidebarGeometry.iconSize)
    spinner?.frame = icon.frame
    titleRow.frame = NSRect(x: textLeading, y: 0, width: width, height: bounds.height)
    let added = ceil(addedField?.intrinsicContentSize.width ?? 0)
    let removed = ceil(removedField?.intrinsicContentSize.width ?? 0)
    let counts = added + removed + 5
    let review = ceil(reviewButton?.intrinsicContentSize.width ?? 0)
    let showCounts = addedField != nil && width >= counts + 41
    let showReview = reviewButton != nil && width >= review + 41
    let center = floor((bounds.height - 16) / 2)
    let stacked = showCounts && showReview
    let countsY = center + (stacked ? 8 : 0)
    let reviewY = center - (stacked ? 8 : 0)
    changesButton.isHidden = !showCounts
    changesButton.frame = NSRect(
      x: textLeading + width - counts, y: countsY, width: counts, height: 16)
    addedField?.isHidden = !showCounts
    removedField?.isHidden = !showCounts
    reviewButton?.isHidden = !showReview
    if showCounts {
      addedField?.frame = NSRect(x: width - counts, y: countsY, width: added, height: 16)
      removedField?.frame = NSRect(x: width - removed, y: countsY, width: removed, height: 16)
    }
    if showReview {
      reviewButton?.frame = NSRect(x: width - review, y: reviewY, width: review, height: 16)
    }
    let badges = max(showCounts ? counts : 0, showReview ? review : 0)
    var nameWidth = max(0, width - (badges > 0 ? badges + 5 : 0))
    branchField?.frame = NSRect(x: textLeading, y: bottom, width: nameWidth, height: 14)
    nameField.frame = NSRect(x: 0, y: nameY, width: nameWidth, height: 16)
    if let detailField {
      // Keep text clear of the outline's rounded trailing edge. Include a
      // little glyph overhang instead of clipping the final letter.
      let detailRight = max(0, width - 8)
      let detailWidth = min(detailRight, ceil(detailField.intrinsicContentSize.width) + 4)
      nameWidth = max(0, detailRight - detailWidth - 8)
      nameField.frame.size.width = nameWidth
      detailField.frame = NSRect(
        x: max(0, detailRight - detailWidth), y: nameY, width: detailWidth, height: 16)
    }
  }
}

extension NSView {
  func fadeSidebar(to opacity: CGFloat, duration: TimeInterval = 0.14) {
    guard window != nil, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
      alphaValue = opacity
      return
    }
    NSAnimationContext.runAnimationGroup { context in
      context.duration = duration
      context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
      animator().alphaValue = opacity
    }
  }
}
