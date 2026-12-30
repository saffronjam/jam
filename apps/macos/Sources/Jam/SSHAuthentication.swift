import AppKit
import SwiftUI

struct SSHAuthenticationForm: View {
  let prompt: String
  let confirmingHost: Bool
  let finish: (String?) -> Void
  @State private var password = ""
  @FocusState private var editingPassword: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Label(
        confirmingHost ? "Verify SSH host" : "SSH authentication",
        systemImage: confirmingHost ? "checkmark.shield" : "lock"
      )
      .font(.title3.weight(.semibold))
      Text(prompt).font(.callout.monospaced()).lineSpacing(3)
        .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
      if !confirmingHost {
        SecureField("Password or passphrase", text: $password)
          .focused($editingPassword).onSubmit { finish(password) }
      }
      HStack {
        Spacer()
        Button("Cancel") { finish(nil) }
          .keyboardShortcut(confirmingHost ? .defaultAction : .cancelAction)
        Button(confirmingHost ? "Trust Host" : "Continue") {
          finish(confirmingHost ? "yes" : password)
        }.keyboardShortcut(confirmingHost ? nil : .defaultAction)
      }
    }
    .padding(24).frame(width: 440)
    .onAppear { editingPassword = !confirmingHost }
    .onExitCommand { finish(nil) }
  }
}

/// OpenSSH launches the same executable in a separate process and reads one answer from stdout.
func handleSSHAskpass() {
  let environment = ProcessInfo.processInfo.environment
  guard environment["SSH_ASKPASS_REQUIRE"] == "force", CommandLine.arguments.count == 2 else {
    return
  }
  let prompt = CommandLine.arguments[1]
  let app = NSApplication.shared
  app.setActivationPolicy(.accessory)
  let appearance = try? JamConfig.load().appearance
  app.appearance =
    appearance == "dark"
    ? NSAppearance(named: .darkAqua)
    : appearance == "light" ? NSAppearance(named: .aqua) : nil
  let confirmingHost = environment["SSH_ASKPASS_PROMPT"] == "confirm" || prompt.contains("yes/no")
  guard let answer = askSSH(prompt: prompt, confirmingHost: confirmingHost, theme: .saved) else {
    exit(1)
  }
  print(answer)
  exit(0)
}

func askSSH(prompt: String, confirmingHost: Bool, theme: JamTheme) -> String? {
  let app = NSApplication.shared
  let window = NSPanel(
    contentRect: .zero, styleMask: [.titled, .fullSizeContentView],
    backing: .buffered, defer: false)
  window.title = "SSH Authentication"
  window.titleVisibility = .hidden
  window.titlebarAppearsTransparent = true
  window.backgroundColor = theme.background
  window.isReleasedWhenClosed = false
  var answer: String?
  let form = SSHAuthenticationForm(prompt: prompt, confirmingHost: confirmingHost) { response in
    answer = response
    app.stopModal(withCode: response == nil ? .cancel : .OK)
  }
  let content = NSHostingView(
    rootView: form.modifier(JamSheetSurface()).jamTheme(theme).ignoresSafeArea())
  window.contentView = content
  window.setContentSize(content.fittingSize)
  let bounds = app.mainWindow?.frame ?? NSScreen.main?.visibleFrame ?? .zero
  if !bounds.isEmpty {
    window.setFrameOrigin(
      NSPoint(
        x: (bounds.midX - window.frame.width / 2).rounded(),
        y: (bounds.midY - window.frame.height / 2).rounded()))
  }
  app.activate(ignoringOtherApps: true)
  window.makeKeyAndOrderFront(nil)
  let result = app.runModal(for: window)
  window.orderOut(nil)
  return result == .OK ? answer : nil
}
