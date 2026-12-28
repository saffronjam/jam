import CJam
import SwiftUI

struct UsageSelection: Identifiable {
  let id = UUID()
  let report: AgentUsageReport
  let endpoint: String
  let machine: String
}

struct UsageResetSource: Equatable {
  let endpoint: String
  let profile: String
  let machine: String
}

struct UsageDetails: View {
  @EnvironmentObject private var store: Store
  @Environment(\.dismiss) private var dismiss
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  let selection: UsageSelection
  @ObservedObject var cache: UsageResetCache
  private var cacheKey: String { selection.report.id }
  private var credits: ResetCredits? {
    if store.isUIPreview {
      if report.accountKey == nil { return nil }
      return ResetCredits(
        available: previewRedeemed || report.loginRequired ? 0 : 1, credits: nil
      )
    }
    return cache.snapshot(for: cacheKey)?.credits
  }
  private var resetError: String? { cache.errors[cacheKey] }
  private var redeeming: Bool {
    store.isUIPreview ? store.uiDebug?.dialog == .resetting : cache.redeeming.contains(cacheKey)
  }
  private func close() {
    if store.isUIPreview { store.uiDebug?.dialog = nil } else { dismiss() }
  }
  @State private var confirmation: ResetCredits.Credit?
  @State private var refreshingCredits = false
  private var applyingReset: Bool { redeeming || refreshingCredits }
  private enum Feedback {
    case done, alreadyUsed, failed
    var label: String {
      switch self {
      case .done: "Use free reset"
      case .alreadyUsed: "Success"
      case .failed: "Failed"
      }
    }
  }
  @State private var feedback: Feedback?
  @State private var previewRedeemed = false
  @State private var detailsHeight: CGFloat = 0

  private var current: AgentUsageReport? {
    let selected = store.agentUsage[selection.endpoint]?.first {
      $0.profileKey == selection.report.profileKey && $0.id == selection.report.id
    }
    guard let source = store.usageResetSource(for: selection.report, preferred: selection.endpoint),
      source.endpoint != selection.endpoint,
      let alternate = store.agentUsage[source.endpoint]?.first(where: {
        $0.profileKey == source.profile && $0.id == selection.report.id
      }), (alternate.lastSuccessAt ?? 0) > (selected?.lastSuccessAt ?? 0)
    else { return selected }
    return alternate
  }
  private var report: AgentUsageReport { current ?? selection.report }
  private var stale: Bool { current == nil || store.usageUnavailable(selection.endpoint) }
  private var resetSource: UsageResetSource? {
    store.usageResetSource(for: report, preferred: selection.endpoint)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      HStack(spacing: 8) {
        AgentBrandIcon(provider: report.provider).accessibilityHidden(true)
        Text("\(report.name) usage").font(.title3.weight(.semibold)).fixedSize()
        Spacer(minLength: 0)
        if let account = report.accountLabel {
          Text(account).font(.caption).foregroundStyle(.secondary)
            .lineLimit(1).truncationMode(.middle).help(account).textSelection(.enabled)
        }
      }
      Rectangle().fill(Color(nsColor: store.theme.paneBorder(focused: false))).frame(height: 1)
      ScrollView {
        details.onGeometryChange(for: CGFloat.self) {
          $0.size.height
        } action: { height in
          let animate = detailsHeight > 0 && !reduceMotion
          withAnimation(animate ? .easeInOut(duration: 0.18) : nil) {
            detailsHeight = height
          }
        }
      }.scrollBounceBehavior(.basedOnSize).frame(height: min(detailsHeight, 395))
      Rectangle().fill(Color(nsColor: store.theme.paneBorder(focused: false))).frame(height: 1)
      HStack {
        if let updated = report.lastSuccessAt {
          Text("Updated \(timestamp(updated))").font(.caption).foregroundStyle(.secondary)
        }
        Spacer()
        Button("Done") { close() }.keyboardShortcut(.defaultAction)
      }
    }
    .foregroundStyle(Color(nsColor: .labelColor))
    .buttonStyle(UsageActionStyle(theme: store.theme))
    .padding(16).frame(width: 400).frame(maxHeight: 550)
    .background(Color(nsColor: store.theme.menuBackground))
    .onChange(of: store.agentUsage[selection.endpoint]) {
      if let active = store.agentUsage[selection.endpoint]?.first(where: {
        $0.profileKey == selection.report.profileKey
      }), !active.hasDetails {
        close()
      }
    }
    .onChange(of: credits?.redeemable.map(\.id)) {
      if !applyingReset, let confirmation,
        credits?.redeemable.contains(where: { $0.id == confirmation.id }) != true
      {
        self.confirmation = nil
      }
    }
    .task(id: resetSource) {
      if store.isUIPreview {
        switch store.uiDebug?.dialog {
        case .reset, .resetting: confirmation = credits?.redeemable.first
        case .resetError, .resetDone, .resetUsed:
          confirmation = credits?.redeemable.first
          if let confirmation { await redeem(confirmation) }
        default: break
        }
        return
      }
      guard report.accountKey != nil else { return }
      while !Task.isCancelled {
        await loadCredits()
        do { try await Task.sleep(for: .seconds(UsageResetCache.refreshInterval)) } catch { return }
      }
    }
  }

  private var details: some View {
    VStack(alignment: .leading, spacing: 14) {
      if !report.windows.isEmpty || report.extra?.percent != nil {
        UsageBars(windows: report.windows, detailed: true, extra: report.extra)
      }
      if report.windows.isEmpty && report.extra?.percent == nil && report.error == nil,
        let message = report.availabilityText
      {
        Text(message).foregroundStyle(.secondary)
      }
      if let extra = report.extra {
        if let balance = extra.balance {
          Text("\(balance.formatted(.number.precision(.fractionLength(0)))) \(extra.unit)")
            .foregroundStyle(.secondary)
        }
        if extra.percent == nil, let amount = extra.amount {
          Text("\(extra.label) · \(amount)").foregroundStyle(.secondary)
        }
      }
      if let error = report.detailsError { ErrorNotice(message: error) }
      if report.needsKeychainAccess, selection.endpoint.isEmpty, current != nil {
        UsageKeychainAccess(report: report)
      }
      if stale {
        Text("Showing last known usage from \(selection.machine).").font(.caption).foregroundStyle(
          .secondary)
        Text("Reconnect to check availability.").font(.caption).foregroundStyle(.secondary)
      } else if (credits?.available ?? 0) > 0 || resetError != nil || applyingReset
        || feedback != nil || report.accountKey == nil
      {
        Rectangle().fill(Color(nsColor: store.theme.paneBorder(focused: false))).frame(height: 1)
        resetSection
      }
    }.frame(maxWidth: .infinity, alignment: .leading)
  }

  private var resetSection: some View {
    VStack(alignment: .leading, spacing: 7) {
      if let source = resetSource, source.endpoint != selection.endpoint {
        Text("Using this account on \(source.machine)").font(.caption).foregroundStyle(.secondary)
      }
      if confirmation != nil || applyingReset {
        Text("Use one free reset for \(report.accountLabel ?? "this account")?")
          .transition(.opacity)
        HStack {
          Spacer()
          Button("Cancel") { confirmation = nil }
          Button {
            guard let selected = confirmation, !applyingReset else { return }
            Task { await redeem(selected) }
          } label: {
            HStack(spacing: 6) {
              if applyingReset {
                Group {
                  if let feedback {
                    Image(systemName: feedback == .failed ? "xmark.circle" : "checkmark.circle")
                      .accessibilityLabel(feedback == .failed ? "Failed" : "Success")
                  } else {
                    applyingSpinner
                  }
                }.frame(width: 16, height: 16)
                  .transition(.opacity.combined(with: .move(edge: .leading)))
              }
              ZStack {
                Text("Use free reset").hidden().accessibilityHidden(true)
                Text(feedback?.label ?? "Use free reset").contentTransition(.opacity)
              }
            }
          }
        }.disabled(applyingReset).frame(minHeight: 24).transition(.opacity)
      } else if let credits {
        ForEach(credits.redeemable) { credit in
          HStack {
            VStack(alignment: .leading, spacing: 3) {
              Text(credit.title ?? "\(report.name) limit reset").fontWeight(.medium)
              if let expires = credit.expiresAt {
                Text("Expires \(timestamp(expires))").font(.caption).foregroundStyle(.secondary)
              }
            }
            Spacer()
            Button("Use reset…") { confirmation = credit }
          }
        }
      }
      if !applyingReset {
        if let resetError {
          Text(resetError).font(.caption).foregroundStyle(.secondary)
          Button("Retry") { Task { await loadCredits(force: true) } }.disabled(redeeming)
        } else if report.accountKey == nil {
          Text("Account identity unavailable. Refresh usage after signing in.").font(.caption)
            .foregroundStyle(.secondary)
        } else if let credits, credits.available > 0 && credits.redeemable.isEmpty {
          Text("No reset is currently claimable.").font(.caption).foregroundStyle(.secondary)
        }
      }
    }
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: confirmation != nil)
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: applyingReset)
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: feedback)
  }

  private var applyingSpinner: some View {
    ProgressView().controlSize(.small).accessibilityLabel("Applying reset")
  }

  private func timestamp(_ seconds: Int64) -> String {
    Date(timeIntervalSince1970: Double(seconds)).formatted(date: .abbreviated, time: .shortened)
  }

  private func request(_ method: String, additional: [String: String] = [:]) async -> [String: Any]
  {
    guard let account = selection.report.accountKey else { return [:] }
    let source = resetSource
    let provider = selection.report.provider
    let params = additional.merging(["account": account, "profile": source?.profile ?? ""]) {
      _, pinned in pinned
    }
    return await Task.detached(priority: .utility) { () -> [String: Any] in
      if let source { return rpc([method: params], endpoint: source.endpoint) }
      // Older daemons can still report an account. Use the Mac's login only
      // after the native client verifies the same provider account and organization.
      guard let data = try? JSONSerialization.data(withJSONObject: [method: params]),
        let request = String(data: data, encoding: .utf8)
      else { return [:] }
      let reply = nativeString(jam_configured_usage_reset(provider, request))
      return (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any] ?? [:]
    }.value
  }

  @MainActor private func loadCredits(force: Bool = false) async {
    guard !store.isUIPreview, !stale, selection.report.accountKey != nil else { return }
    await cache.refresh(cacheKey, force: force) {
      let reply = await request("UsageResetCredits")
      guard let reading = reply["UsageResetCredits"] else {
        throw NSError(
          domain: "JamUsage", code: 1,
          userInfo: [
            NSLocalizedDescriptionKey: reply["error"] as? String ?? "Reset availability is unknown."
          ])
      }
      let decoder = JSONDecoder()
      decoder.keyDecodingStrategy = .convertFromSnakeCase
      return try decoder.decode(
        ResetCredits.self, from: JSONSerialization.data(withJSONObject: reading))
    }
  }

  @MainActor private func redeem(_ credit: ResetCredits.Credit) async {
    if store.isUIPreview {
      refreshingCredits = true
      do { try await Task.sleep(for: .milliseconds(650)) } catch { return }
      switch store.uiDebug?.dialog {
      case .resetError: feedback = .failed
      case .resetUsed: feedback = .alreadyUsed
      default: feedback = .done
      }
      await finishFeedback()
      return
    }
    guard !stale, let account = selection.report.accountKey, cache.beginRedemption(cacheKey) else {
      return
    }
    feedback = nil
    // Keep the same attempt across popover dismissal or restart if the reply is lost.
    let attemptKey = "usageReset.\(account).\(credit.id.map { "id." + $0 } ?? "next")"
    let attempt = JamDefaults.shared.string(forKey: attemptKey) ?? UUID().uuidString
    JamDefaults.shared.set(attempt, forKey: attemptKey)
    var params = ["attempt": attempt]
    params["credit"] = credit.id
    let endpoint = resetSource?.endpoint ?? selection.endpoint
    let reply = await request("RedeemUsageReset", additional: params)
    let outcome = reply["UsageResetOutcome"] as? String
    switch outcome {
    case "reset": feedback = .done
    case "alreadyRedeemed": feedback = .alreadyUsed
    default:
      feedback = .failed
      let reason = outcome ?? reply["error"] as? String ?? "Missing provider response"
      JamLog.warning("Usage reset failed", details: reason)
    }
    if reply["UsageResetOutcome"] != nil { JamDefaults.shared.removeObject(forKey: attemptKey) }
    if outcome == "reset" || outcome == "alreadyRedeemed" {
      store.refreshUsageAfterReset(endpoint: endpoint, account: account)
    }
    refreshingCredits = true
    cache.finishRedemption(
      cacheKey, invalidate: outcome != "nothingToReset" && outcome != "cooldown")
    let refresh = Task { await loadCredits(force: true) }
    await finishFeedback()
    await refresh.value
  }

  @MainActor private func finishFeedback() async {
    do { try await Task.sleep(for: .milliseconds(feedback == .failed ? 2200 : 1450)) } catch {
      return
    }
    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.18)) {
      if store.isUIPreview { previewRedeemed = feedback != .failed }
      feedback = nil
      confirmation = nil
      refreshingCredits = false
    }
  }
}

private struct UsageActionStyle: ButtonStyle {
  let theme: JamTheme
  @Environment(\.isEnabled) private var enabled
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.font(.callout.weight(.medium))
      .foregroundStyle(Color(nsColor: theme.accent))
      .padding(.horizontal, 10).padding(.vertical, 4)
      .background(
        Color(nsColor: theme.accent).opacity(configuration.isPressed ? 0.22 : 0.10),
        in: RoundedRectangle(cornerRadius: 6)
      )
      .opacity(enabled ? 1 : 0.45)
  }
}
