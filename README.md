<p align="center"><img src="assets/jam-logo.svg" width="112" alt="Jam"></p>
<h1 align="center">Jam</h1>
<p align="center">A native macOS and Linux terminal for working with AI agents across projects and machines.</p>

![Jam with split terminals, a coordinator, and a worktree](docs/images/hero.png)

<sub>Claude implements terminal search while Codex reviews it and runs the tests. Quota values use sample data. Regenerate with `python3 docs/images/capture.py`.</sub>

Jam keeps terminals, Git worktrees, and agent conversations together. Work locally or connect to another Mac or a Linux machine over SSH. Give a workspace coordinator a task, follow its workers, and keep the terminals within reach.

- Native SwiftUI and GTK interfaces with GPU-rendered terminals, tabs, and split panes.
- Workspaces and worktrees with Git summaries and individual activity indicators.
- Claude and Codex integrations, usage reporting, and workspace or worktree coordinators.
- Durable task assignments and agent inboxes, with saved conversation recovery.
- Remote terminals shared with your own Mac or Linux server over SSH.

## Install

**macOS (Apple Silicon, macOS 14+)**. Download the Mac ZIP from [GitHub Releases](https://github.com/saffronjam/jam/releases/latest), unzip it, and move `Jam.app` to `~/Applications`. Builds are ad-hoc signed. On first launch, macOS may ask you to approve Jam in **System Settings → Privacy & Security**. To install the CLI, run `~/Applications/Jam.app/Contents/Resources/bin/jam install-cli` and add `~/.local/bin` to your PATH.

**Linux (x86-64, Wayland)**. Download **Jam-x86_64.AppImage** from the release. Save it in a writable folder, mark it executable, and open it. For example, from the download folder:

```sh
chmod +x Jam-x86_64.AppImage
./Jam-x86_64.AppImage
```

The AppImage includes GTK, Jam's CLI, and its server. It targets Ubuntu 24.04 or newer and distributions with glibc 2.39 or later. Run `./Jam-x86_64.AppImage --cli --help` for terminal commands. On systems without FUSE, use `APPIMAGE_EXTRACT_AND_RUN=1 ./Jam-x86_64.AppImage`.

Linux **remote servers** support x86-64 and ARM64 with glibc 2.36+, Python 3, tar, and systemd user services. Jam carries their installers and connects over SSH.

## Upgrades

Choose **Upgrade available** in the toolbar, or check manually in **Settings → General**. On Linux, Jam verifies the signed AppImage and replaces the file you launched, including if you renamed it. Restarting the desktop reconnects to running terminals. A server update is a separate action in **Machines**.

On macOS, you can also use **Jam → Check for Updates…** or run `jam upgrade`. On Linux, `./Jam-x86_64.AppImage --cli upgrade` updates the file for the next launch. [Upgrade behavior](docs/upgrading.md)

## Agents

Install and sign in to Claude Code or Codex separately. Jam detects integrations on each machine; enable the ones you want in Settings. Ordinary terminal commands remain available regardless of integration settings.

In **New Worktree**, choose **New branch** and its starting revision, or **Existing branch** to check out a local branch. The branch picker shows where a branch is already checked out.

Right-click a workspace or worktree to add a coordinator. Coordinators have a dedicated sidebar entry and can delegate work into separate worktrees. New features use a worktree unless you explicitly request the existing checkout. Publishing, pushing, and merging follow your instructions.

Read [coordinator behavior](docs/coordinators.md) for roles, instructions, task delivery, and recovery. Agent usage may require granting Jam access to the provider's credentials in Keychain.

## File previews

Control-click a file path in terminal output to preview it beside the terminal. The expand button opens a larger view. Scroll through long text files in either direction. Jam fetches more text as you approach it and highlights common source and config files, including Rust, TypeScript, JavaScript, JSON, TOML, and YAML. Markdown opens formatted with tables and Mermaid diagrams. Choose **Raw** to read the source. A link to a specific line opens in Raw view, as do Markdown files over 2 MiB.

In Raw view, **Show Git changes** opens a read-only side-by-side comparison of HEAD and the working file with syntax highlighting. New files open in a single pane. Split comparisons support text up to 16 MiB per side.

MP4 and MOV files play with macOS controls and keep their playback position when expanded. Jam reads the requested ranges from the machine that owns the pane. **Settings → Integrations** shows which file previews are available for each machine.

## Remote machines

Choose **Add Machine** in the sidebar and enter your SSH destination. Jam shows the operating system, server version, and active sessions before you connect or install. To use the terminals already open on your home Mac, sign in over SSH as the same user and choose **Connect**.

Saved layouts and agent conversations can be restored after a server restart. Ordinary running shell processes do not survive that restart. See [remote workspaces](docs/remote-workspaces.md).

## Build

Install Python 3.11 or later, Xcode 26.5 (or Command Line Tools with macOS SDK 26.5), Rust through rustup, and [just](https://github.com/casey/just). The repository pins Rust and downloads a checksum-verified Zig toolchain into `.cache`.

Local and CI builds share the SDK pin in [`scripts/macos-toolchain.json`](scripts/macos-toolchain.json). Both check and release workflows select that Xcode explicitly. Builds verify the SDK before compiling and check the app executable before packaging, so an older SDK cannot silently restore the legacy sidebar and colors. The deployment target remains macOS 14; the build SDK does not raise the minimum supported OS.

```sh
just dev           # Build and launch the native app on macOS or Linux
just dev --build-remote-bundles  # On Linux, also build missing server bundles for SSH setup
just preview       # Open the macOS UI preview
just check         # Workspace tests, lint and formatting checks, plus the app build on macOS
just test core     # Limit Rust tests to the core, client and CLI packages
just test mac-ui   # Foreground macOS window and input checks
just remote-build  # Build both Linux server architectures using Docker
just bundle        # Package the app with its remote servers
```

The default test run covers the Rust workspace, Python tests and snapshot checks. On macOS it also covers Swift logic and offscreen Markdown rendering. The foreground macOS UI suite and the Linux KWin suites run separately.

Developer binaries and caches stay inside the checkout. Release builds must include both Linux server archives and all dependency notices.

### Linux development

The native x86-64 client uses GTK 4 and libadwaita on Wayland. It opens local and SSH workspaces, tabs, split panes and Git worktrees. It reads the same `config.toml` as the macOS client. Ctrl+Shift+P opens the command palette. Ctrl+Shift+E and Ctrl+Shift+O split the terminal. Settings → Keyboard changes the bindings.

For local UI work, run `just dev` to build the Linux client and open the current directory. It reuses matching server archives and skips missing ones. Use `just dev --build-remote-bundles` to build any missing Linux server archives before testing remote setup.

With GTK 4.14+ and libadwaita 1.5+ development packages installed, Jam builds with the local Rust and C/C++ toolchain and libclang. On Fedora Atomic, both commands can also build with rootless Podman and launch the result on the host. Source builds use the host GTK and libadwaita runtimes. Jam uses a Vulkan driver for terminal rendering. Formatted previews use WebKitGTK 6.0. Video playback uses GTK's GStreamer media backend and the installed codecs.

```sh
python3 scripts/bootstrap.py
PATH="$PWD/.cache/zig:$PATH" python3 scripts/package-linux.py --prefix "$HOME/.local"
"$HOME/.local/bin/Jam" --directory "$PWD"
```

Run `just linux-ui-test` to exercise the installed terminal in a private KWin session with rootless Podman. Pass individual case IDs to reproduce a journey locally. Run `just linux-ui-parity` for the full suite with a real SSH guest and signed update fixtures. [Desktop acceptance suite](e2e/README.md)

## Architecture

A Rust daemon owns terminal sessions. The SwiftUI and GTK clients use the shared Rust terminal renderer. Both desktop clients and the CLI talk to the daemon through the same protocol.

[Architecture](docs/architecture.md) · [Protocol](docs/protocol.md) · [Dependency licenses](docs/dependencies.md)

## License

Jam's original code and artwork are [MIT licensed](LICENSE). Bundled components retain their own licenses. Claude, Codex, and other third-party names and marks belong to their respective owners.
