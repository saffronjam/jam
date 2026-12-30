# Build from source

Install Python 3.11 or later, Rust through rustup, and [just](https://github.com/casey/just). The repository pins Rust and downloads a checksum-verified Zig toolchain.

- **macOS** requires Xcode 26.5 or Command Line Tools with macOS SDK 26.5. Local builds and CI use the same [SDK pin](../scripts/macos-toolchain.json).
- **Linux** requires an x86-64 Wayland desktop. For a native build, install GTK 4.14+, libadwaita 1.5+, and GStreamer base development packages, a C/C++ toolchain, and libclang. SVG previews and native tests need the librsvg pixbuf loader (`librsvg2-common` on Ubuntu). On Fedora Atomic, `just dev` can build with rootless Podman and launch on the host. Terminal rendering uses Vulkan, formatted previews use WebKitGTK 6.0, and video playback uses GTK’s GStreamer backend.

Run this from the checkout to build and launch Jam.

```sh
just dev
```

On macOS, use `just build` to build without launching. With Swift 6.4 and standalone Command Line Tools, Jam calls the Swift compiler directly to avoid [invalid test framework paths added by Swift Build](https://github.com/swiftlang/swift-package-manager/issues/10557). Other toolchains use SwiftPM. Both paths link the Rust library and verify the packaged executable’s SDK and deployment target.

On Linux, this reuses available server bundles. Use `just dev --build-remote-bundles` to build missing bundles when testing SSH setup.

## Private Linux test sessions

Use `just test native` for GTK tests. Run ad hoc GTK probes with the same wrapper.

```sh
bash scripts/linux-test-session xvfb-run -a python3 path/to/probe.py
```

The wrapper creates a private `XDG_RUNTIME_DIR` before starting D-Bus and removes it on exit.
Never start a private session bus with your login runtime directory. A service started by the bus
can [replace the desktop document portal mount](https://github.com/flatpak/xdg-desktop-portal/issues/2140)
and leave Flatpak apps unable to launch. Setting the directory inside the probe is too late.

## Diagnostics

Jam uses `crates/jam-log` for timestamped diagnostics. Each record includes UTC time to the millisecond, severity and source. Linux, the CLI and the server write to stderr. A desktop-launched server redirects stderr to `jamd.log` in the Jam state directory. macOS uses the system log and mobile uses the Flutter console.

Use `jam_log::warn!` in Rust, `JamLog` in Swift and `logWarning` in Dart. Log a failure when the operation fails. Redisplaying the same warning should stay quiet. Keep secrets, terminal content, command responses and interactive prompts out of diagnostics.

## Preview UI states

On Linux or macOS, go to **Settings → General → Developer**, enable **UI debug mode**, and choose **Save**.
Jam opens a temporary preview with three sample worktrees. It leaves your running terminals alone and creates no Git checkouts.
Use **Exit UI Debug** next to the settings gear to return to your session. The preview discards all sample changes.

Drag the panel by its title. It stays above the sample dialogs and warnings.
Use the chevron to collapse it or **Reset** to restore the sample values.

- **Worktrees** lets you select a project, worktree, coordinator or remote checkout. Click any online workspace in the sidebar. If the active machine goes offline, its status replaces the panes until it reconnects.
- **Panes** controls agent activity, progress, preview links and splits. Choose a running state to show progress and links.
- **Window** adjusts sidebar width, server status and agent usage. Click a signed-in usage card or remote machine for details. Right-click a machine for server actions.
- **Dialogs** lets you filter and open samples. Choose a settings state to jump to the relevant page, or click the gear to edit a disposable draft. The reset examples show success, an already-used credit and failure in the confirmation button.
- **Upgrades** shows the update check, download, verification, restart confirmation and recovery states. **Applying** combines installation and restart. **Complete** shows the new version in a toast.

Right-click a sample workspace or worktree to open its usual context menu. Rename, Tint, and Convert to Workspace affect only the preview.
To try **Move to Workspace…**, convert one worktree first so another has a destination on the same machine.

Use **+** beside the tabs to add a sample shell. Double-click a tab to rename it inline.
Switch between the shell and an agent to see the workspace icon follow the active pane. Shells show a folder for a top-level workspace or a branch for a worktree. The activity indicator still reflects all agents in that workspace.
Click the progress bar in a pane header to see the individual steps.

The preview uses in-memory examples. Settings, server operations, usage resets and upgrades have no external effects.
Some dialogs are visual samples, so their action buttons may dismiss them or advance to another example.

## Development commands

| Command | Purpose |
| --- | --- |
| `just check` | Run workspace tests, lint, formatting checks, and the app build on macOS |
| `just test core` | Run the Rust core, client, and CLI tests |
| `just preview` | Open the macOS UI preview |
| `just test native` | Run native GTK or AppKit controls and window checks |
| `just verify TAB-001` | Run one scenario by its coverage ID |
| `just design list` | Browse the [design references](design/README.md) and available screenshot cases |
| `just verify` | Run local checks, native tests and the installed desktop suite |
| `just remote-build` | Build both Linux server architectures |
| `just bundle` | Package the app with its remote servers |

[Architecture](architecture.md) · [Protocol](protocol.md) · [Desktop acceptance suite](../e2e/README.md) · [MIT license](../LICENSE) · [Dependency licenses](dependencies.md)
