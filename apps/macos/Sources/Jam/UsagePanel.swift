import SwiftUI

extension Store {
  func authorizeUsage(profile: String, completion: @escaping (String?) -> Void) {
    if isUIPreview {
      uiDebug?.options.usage = "Meters"
      completion(nil)
      return
    }
    DispatchQueue.global(qos: .utility).async {
      let result = rpc(["AuthorizeUsage": ["profile": profile]])
      DispatchQueue.main.async {
        self.usagePolled[""] = .distantPast
        self.refreshAgentUsage()
        completion(result["error"] as? String)
      }
    }
  }
  var usagePages: [AgentUsagePage] {
    AgentUsagePage.build(
      reports: agentUsage.mapValues {
        $0.filter { config?.enabledAgents.contains($0.provider) != false }
      }, machines: [("", "Local")] + remotes.map { ($0.id, $0.name) },
      unavailable: Set(([""] + remotes.map(\.id)).filter { usageUnavailable($0) }))
  }
  func usageUnavailable(_ endpoint: String) -> Bool {
    (endpoint.isEmpty ? !connected : remoteMessages[endpoint] != "Connected")
      || usageErrors[endpoint] != nil
  }
  func usageResetSource(for report: AgentUsageReport, preferred: String) -> UsageResetSource? {
    guard let account = report.accountKey else { return nil }
    let capability = report.provider == "claude" ? "claude_usage_resets" : "usage_reset_credits"
    let machines = [("", "Local")] + remotes.map { ($0.id, $0.name) }
    // A legacy machine can supply the freshest reading. Another logged-in
    // machine can redeem only when the provider's scoped account key matches.
    for (endpoint, name) in machines.filter({ $0.0 == preferred })
      + machines.filter({ $0.0 != preferred })
    {
      guard !usageUnavailable(endpoint),
        capabilitiesByEndpoint[endpoint]?.contains(capability) == true,
        let profile = agentUsage[endpoint]?.first(where: {
          !$0.loginRequired && $0.provider == report.provider && $0.accountKey == account
        })
      else { continue }
      return UsageResetSource(endpoint: endpoint, profile: profile.profileKey, machine: name)
    }
    return nil
  }
  func refreshUsageAfterReset(endpoint: String, account: String) {
    let previous = agentUsage[endpoint]?.first { $0.accountKey == account }
    usagePolled[endpoint] = .distantPast
    refreshAgentUsage()
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
      guard let current = self.agentUsage[endpoint]?.first(where: { $0.accountKey == account }),
        current.windows == previous?.windows, current.lastSuccessAt == previous?.lastSuccessAt
      else { return }
      self.usagePolled[endpoint] = .distantPast
      self.refreshAgentUsage()
    }
  }

  func refreshAgentUsage() {
    for endpoint in [""] + remotes.map(\.id) {
      let available = endpoint.isEmpty ? connected : remoteMessages[endpoint] == "Connected"
      guard available, !serverBusy.contains(endpoint), !usageLoading.contains(endpoint),
        Date().timeIntervalSince(usagePolled[endpoint] ?? .distantPast) >= 3
      else { continue }
      if let capabilities = capabilitiesByEndpoint[endpoint], !capabilities.contains("agent_usage")
      {
        continue
      }
      usageLoading.insert(endpoint)
      usagePolled[endpoint] = Date()
      let known = capabilitiesByEndpoint[endpoint]
      let generation = serverGenerations[endpoint, default: 0]
      let remoteGeneration = remoteConnectionGenerations[endpoint, default: 0]
      DispatchQueue.global(qos: .utility).async {
        let capabilities =
          known ?? Set(rpc("Capabilities", endpoint: endpoint)["Capabilities"] as? [String] ?? [])
        let reply =
          capabilities.contains("agent_usage") ? rpc("AgentUsage", endpoint: endpoint) : [:]
        let reports = reply["AgentUsage"].flatMap {
          try? JSONSerialization.data(withJSONObject: $0)
        }
        .flatMap { try? JSONDecoder().decode([AgentUsageReport].self, from: $0) }
        DispatchQueue.main.async {
          self.usageLoading.remove(endpoint)
          guard self.serverGenerations[endpoint, default: 0] == generation,
            self.remoteConnectionGenerations[endpoint, default: 0] == remoteGeneration,
            endpoint.isEmpty || self.remotes.contains(where: { $0.id == endpoint })
          else { return }
          // A transient failed capabilities request must not cache an empty set.
          if !capabilities.isEmpty { self.capabilitiesByEndpoint[endpoint] = capabilities }
          if let reports {
            if self.agentUsage[endpoint] != reports { self.agentUsage[endpoint] = reports }
            self.usageErrors.removeValue(forKey: endpoint)
          } else if let error = reply["error"] as? String {
            self.usageErrors[endpoint] = error
          }
        }
      }
    }
  }
}

struct UsagePanel: View {
  @Environment(\.colorScheme) private var colorScheme
  @EnvironmentObject var store: Store
  @State private var selectedAccount: String?
  @State private var previousAccount: String?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private var motion: Animation? {
    reduceMotion ? nil : .timingCurve(0.22, 0.8, 0.25, 1, duration: 0.24)
  }
  private var headerHeight: CGFloat { pages.count > 1 ? 24 : 14 }
  private var pages: [AgentUsagePage] { store.usagePages }
  private var page: AgentUsagePage? {
    pages.first { $0.id == selectedAccount }
      ?? AgentUsagePage.preferred(in: pages, for: store.currentEndpoint, previous: previousAccount)
  }
  private var shouldDismissDetails: Bool {
    guard let selection = store.usageSelection else { return false }
    guard let page, let report = page.reports.first(where: { $0.id == selection.report.id }),
      report.hasDetails
    else { return true }
    return page.loginRequiredOn[report.id]?.contains(store.currentEndpoint) == true
  }

  private func open(_ report: AgentUsageReport, on page: AgentUsagePage) {
    if let preview = store.uiDebug {
      let same = preview.usageProvider == report.name && preview.dialog?.isUsage == true
      preview.usageProvider = report.name
      preview.dialog = same ? nil : .usage
      return
    }
    guard let endpoint = page.sources[report.id] else { return }
    store.usageSelection = UsageSelection(
      report: report, endpoint: endpoint,
      machine: store.remotes.first { $0.id == endpoint }?.name ?? "Local")
  }

  private func move(_ direction: Int) {
    guard !pages.isEmpty else { return }
    let index = page.flatMap { current in pages.firstIndex { $0.id == current.id } } ?? 0
    selectedAccount = pages[(index + direction + pages.count) % pages.count].id
  }
  var body: some View {
    VStack(spacing: 0) {
      if let page {
        VStack(alignment: .leading, spacing: 9) {
          HStack(spacing: 4) {
            HStack(spacing: 4) {
              Text("USAGE").accessibilityAddTraits(.isHeader)
              if pages.count > 1 { Text("(\(page.label))").lineLimit(1) }
              Spacer(minLength: 0)
            }.font(.caption).foregroundStyle(.secondary)
            if pages.count > 1 {
              Button {
                move(-1)
              } label: {
                Image(systemName: "chevron.left").frame(width: 24, height: 24).contentShape(
                  Rectangle())
              }.help("Previous usage account").accessibilityLabel("Previous usage account")
              Button {
                move(1)
              } label: {
                Image(systemName: "chevron.right").frame(width: 24, height: 24).contentShape(
                  Rectangle())
              }.help("Next usage account").accessibilityLabel("Next usage account")
            }
          }.buttonStyle(.plain).frame(height: headerHeight)
          VStack(alignment: .leading, spacing: 10) {
            ForEach(page.reports) { report in
              UsageCard(
                report: report, showDetails: { open(report, on: page) },
                local: page.sources[report.id] == "",
                loginRequired: page.loginRequiredOn[report.id]?.contains(store.currentEndpoint)
                  == true,
                stale: page.sources[report.id].map(store.usageUnavailable) ?? true
              ).popover(
                item: Binding(
                  get: { store.usageSelection.flatMap { $0.report.id == report.id ? $0 : nil } },
                  set: {
                    if store.usageSelection?.report.id == report.id { store.usageSelection = $0 }
                  }
                ), arrowEdge: .trailing
              ) { selection in
                UsageDetails(selection: selection, cache: store.usageResetCache)
                  .environmentObject(store).jamTheme(store.theme)
                  .preferredColorScheme(colorScheme)
                  .background(
                    Color(nsColor: store.theme.menuBackground),
                    in: RoundedRectangle(cornerRadius: 18, style: .continuous)
                  )
                  .padding(1)
                  .presentationBackground(.clear)
              }.transition(.opacity)
            }
          }.fixedSize(horizontal: false, vertical: true)
        }.padding(.horizontal, 14).padding(.vertical, 8)
          .transition(.opacity)
      }
    }.fixedSize(horizontal: false, vertical: true)
      .animation(motion, value: page)
      .onChange(of: store.currentEndpoint) { previous, _ in
        // Keep a fallback while waiting for the new machine, without pinning it.
        previousAccount =
          selectedAccount
          ?? AgentUsagePage.preferred(in: pages, for: previous, previous: previousAccount)?.id
        selectedAccount = nil
      }
      .onChange(of: shouldDismissDetails) {
        if shouldDismissDetails { store.usageSelection = nil }
      }
  }
}

private struct UsageCard: View {
  @EnvironmentObject private var store: Store
  let report: AgentUsageReport
  let showDetails: () -> Void
  let local: Bool
  let loginRequired: Bool
  let stale: Bool
  private var summary: String {
    var parts = [report.accountLabel].compactMap { $0 }
    if loginRequired { parts.append("Login required") }
    if report.primaryWindows.isEmpty {
      if !report.loginRequired, let message = report.availabilityText { parts.append(message) }
    } else {
      for window in report.primaryWindows {
        let percent = window.percent.map { String(format: "%.0f%%", $0) } ?? "—"
        parts.append("\(window.label) \(percent)")
      }
      if stale || report.error != nil { parts.append("Last known usage") }
    }
    return parts.joined(separator: ", ")
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      if report.hasDetails && !loginRequired {
        Button(action: showDetails) { content }
          .buttonStyle(.plain).help("Usage details")
          .accessibilityLabel("Show \(report.name) usage details")
          .accessibilityValue(summary)
          .debugAnchor(store.isUIPreview ? report.name : nil)
      } else {
        content
      }
      if report.needsKeychainAccess, local {
        UsageKeychainAccess(report: report)
      }
    }
  }
  private var content: some View {
    VStack(alignment: .leading, spacing: 5) {
      HStack(spacing: 5) {
        Text(report.name).font(.caption.weight(.medium))
        if let account = report.accountLabel {
          Text(account).font(.system(size: 9)).foregroundStyle(.secondary).lineLimit(1)
            .truncationMode(.middle).layoutPriority(-1).help(account)
        }
        Spacer(minLength: 0)
        if loginRequired {
          HStack(spacing: 3) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.yellow)
            Text("Login required")
          }.font(.system(size: 10)).fixedSize()
        } else if report.checking {
          ProgressView().controlSize(.mini)
        } else if report.hasDetails && (stale || report.error != nil) {
          Image(systemName: "clock").font(.system(size: 9)).foregroundStyle(.secondary)
        }
      }
      if report.primaryWindows.isEmpty {
        if !report.loginRequired, let message = report.availabilityText {
          Text(message).font(.system(size: 10)).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
        }
      } else {
        UsageBars(windows: report.primaryWindows)
          .opacity(stale || report.error != nil ? 0.5 : 1)
      }
    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
  }
}

struct UsageKeychainAccess: View {
  @EnvironmentObject private var store: Store
  let report: AgentUsageReport
  @State private var authorizing = false
  @State private var authorizationError: String?

  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      Button(authorizing ? "Requesting access…" : "Allow Keychain Access") {
        authorizing = true
        authorizationError = nil
        store.authorizeUsage(profile: report.profileKey) { error in
          authorizing = false
          authorizationError = error
        }
      }.buttonStyle(.bordered).controlSize(.small).disabled(authorizing || report.checking)
      if let authorizationError {
        Text(WarningContent(authorizationError).summary).font(.system(size: 10))
          .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
      }
    }
  }
}

struct UsageBars: View {
  let windows: [AgentUsageWindow]
  var detailed = false
  var extra: AgentUsageExtra? = nil
  private struct Row: Identifiable {
    let id: String
    let label: String
    let percent: Double?
    let detail: String
  }
  var body: some View {
    var rows = windows.map {
      Row(id: $0.key, label: $0.label, percent: $0.percent, detail: $0.renewalText)
    }
    if let extra, let percent = extra.percent, let amount = extra.amount {
      rows.append(Row(id: "capped_extra", label: extra.label, percent: percent, detail: amount))
    }
    let labelFont = NSFont.monospacedSystemFont(
      ofSize: detailed ? 12 : 9, weight: detailed ? .medium : .regular)
    let labelWidth = min(
      detailed ? 100 : 64,
      rows.reduce(CGFloat(20)) { width, window in
        max(width, ceil((window.label as NSString).size(withAttributes: [.font: labelFont]).width))
      })
    let gap: CGFloat = detailed ? 10 : 6
    return VStack(alignment: .leading, spacing: detailed ? 10 : 5) {
      ForEach(rows) { window in
        HStack(alignment: .top, spacing: gap) {
          Text(window.label).font(Font(labelFont)).foregroundStyle(detailed ? .primary : .secondary)
            .lineLimit(1)
            .frame(width: labelWidth, height: detailed ? 17 : 14, alignment: .leading).help(
              window.label)
          VStack(alignment: .leading, spacing: 2) {
            UsageMeter(percent: window.percent).frame(height: detailed ? 8 : 4)
            if detailed {
              Text(window.detail).font(.callout).foregroundStyle(.primary)
            }
          }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, detailed ? 4.5 : 5)
          Text(window.percent.map { String(format: "%.0f%%", $0) } ?? "—")
            .font(.system(size: detailed ? 13 : 9, weight: detailed ? .semibold : .regular))
            .monospacedDigit().foregroundStyle(detailed ? .primary : .secondary)
            .lineLimit(1).fixedSize()
            .frame(width: detailed ? 42 : 28, height: detailed ? 17 : 14, alignment: .trailing)
        }.help(window.detail)
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }
}

private struct UsageMeter: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.jamTheme) private var theme
  let percent: Double?
  var body: some View {
    GeometryReader { geometry in
      ZStack(alignment: .leading) {
        Capsule().fill(Color(nsColor: theme.paneBorder(focused: false)))
        if let percent {
          Capsule().fill(Color(nsColor: theme.usageFill(percent: percent)))
            .frame(width: geometry.size.width * min(1, max(0, percent / 100)))
        }
      }.animation(reduceMotion ? nil : .easeInOut(duration: 0.22), value: percent)
    }
  }
}
