# Getting started

Download Jam for your platform from the [latest release](https://github.com/saffronjam/jam/releases/latest).

## macOS

On an Apple Silicon Mac running macOS 14 or later, unzip the Mac download, move `Jam.app` to `~/Applications`, and open it. The app is ad-hoc signed. If macOS blocks the first launch, approve Jam in **System Settings → Privacy & Security**.

To use `jam` from your shell, run the command below and add `~/.local/bin` to your `PATH`.

```sh
~/Applications/Jam.app/Contents/Resources/bin/jam install-cli
```

## Linux

The x86-64 AppImage runs on Wayland with glibc 2.39 or later (Ubuntu 24.04 or newer, for example). Save the AppImage in a writable folder and run it there.

```sh
chmod +x Jam-x86_64.AppImage
./Jam-x86_64.AppImage
```

For CLI commands, run `./Jam-x86_64.AppImage --cli --help`. On systems without FUSE, launch with `APPIMAGE_EXTRACT_AND_RUN=1 ./Jam-x86_64.AppImage`.

## Open a workspace

Choose **Open Workspace…** and select your project folder. Use **New Worktree** to work on a new or existing Git branch. Control-click a file path in terminal output to preview it beside the terminal.

To work with Claude Code or Codex, install and sign in to the agent on the machine where it will run. Enable it in **Settings → Agents**. To delegate tasks across worktrees, right-click a workspace and add a [coordinator](coordinators.md).

To work over SSH, choose **Add Machine** in the sidebar and enter your SSH destination. See [remote workspaces](remote-workspaces.md) for server requirements and connection options.

Check for updates in **Settings → General**. See [upgrading Jam](upgrading.md) for CLI commands and what happens to running sessions.
