# Remote workspaces

Jam saves SSH destinations in the compact machine list at the bottom of the sidebar. Workspaces stay above it, grouped under collapsible machine names when at least two machines are connected. Connection lights belong to machines; workspace lights report agent activity. Add a machine with the plus above the machine list. Connect explicitly to permit native SSH authentication/host-key prompts; background retries never prompt. SSH configuration, agents and jump hosts are handled by system OpenSSH.

Enter a name and SSH destination and choose **Continue**. The sheet identifies the operating system and CPU, the installed or running version, and available session counts. **Connect** shares the current user's workspaces and terminals. If an update is available, **Upgrade & Connect** also shows how many terminals would close. Installation, startup, takeover, and recovery each require their own explicit action. Jam saves the machine after verifying the connection. **Server Details…** reopens the inspection for a saved machine.

**Open Workspace…** uses the same folder browser on local and remote machines. Click a folder to browse it, or type a path and choose **Go**. **Open Workspace** opens the current folder on the selected machine. **Show hidden folders** includes dot-directories.

On Apple Silicon Macs running macOS 14 or later, enable Remote Login for the account that owns the workspaces. Jam can connect directly to its running desktop daemon. **Install & Connect** on a fresh Mac installs the server, CLI, and skill in `~/Library/Application Support/Jam/servers`. The desktop app and SSH clients use the same per-user socket. After reboot, **Start & Connect** starts the installed daemon on demand. The desktop app updates independently of a separately installed server.

Linux servers require glibc 2.36+, systemd user services, Python 3, tar, and Git for worktrees. **Install & Connect** installs a versioned server under `$XDG_DATA_HOME/jam/servers` (default `~/.local/share/jam/servers`) and enables `jamd.service` for the current user. **Enable Persistence** enables lingering when host policy allows it, so the user service survives the last logout.

`just bundle` includes the Mac ARM64 and both Linux payloads. `just remote-build` produces the Linux archives. `just build` packages the Mac payload and any available Linux archives. On Linux, `just dev` reuses available matching archives. Use `just dev --build-remote-bundles` to build missing Linux archives with Docker or Podman before launch. The app includes the distro and macOS images for offline use.

The SSH connection forwards a private local Unix socket to the remote user's private daemon socket. OpenSSH multiplexes terminal and control channels within that encrypted connection; Jam retains its length-prefixed MessagePack framing. GUI loss or SSH loss does not terminate the service or its children. No public TCP listener is created. The server CLI and skill path are exposed to shells through their environment.

The protocol compatibility tag pins both the Jam generation and Ghostty revision. Incompatible active servers are preserved. Idle upgrades must acquire the daemon's drain guard before stopping it; the guard rejects new mutations. Reboot/server failure retains layout only, not running processes or scrollback. Opening a stopped tab starts fresh shells, never previous commands. On a changed server incarnation, the already visible tab does the same after fresh state arrives; hidden tabs wait until opened. A transport reconnect to the same daemon does not relaunch deliberately exited shells.

Remote object references are qualified by the saved endpoint ID. Paths and names are never rewritten. Cross-machine tab/pane transfers are rejected. Pane sizes follow the last client to focus the pane; background mirrors cannot resize a pane owned by another client. Input is never replayed after reconnect.

CLI examples:

```sh
jam remote add lab dev@dev-server
jam remote list
jam remote install REMOTE_ID build/remote/x86_64.tar.gz
jam --remote lab workspace list
jam --remote lab daemon info
just test remote lab
just test mac-ssh  # Isolated Mac install and lifecycle test using loopback SSH
```

The registry is stored alongside local Jam state as `remotes.json`. Removing an entry leaves the remote service and workspaces intact.

## Server actions

Right-click a machine in the bottom machine list for **Check for Updates**, **Update Server…**, and **Restart Server…**. Local has the same actions. Update detection compares server build IDs, including compatible older builds, and requires a matching bundled server artifact. The connection light continues to report connectivity rather than update status.

The attached confirmation sheet counts running terminals. **Update When Sessions End** waits until all terminal processes have exited, then obtains the server's atomic drain guard. It never treats an idle agent or shell prompt as a stopped terminal. The schedule is saved locally and checked while Jam is running, resuming when the app is reopened. It can be cancelled from the machine menu. **Update and Restart** and **Restart Server** explicitly end running terminals; layout is preserved, but commands are not replayed.

Remote updates verify the requested build and file checksums before stopping anything, activate an immutable build through an atomic symlink, restart the user service, and verify its response. A startup or health-check failure restores the previous executable. Restart uses the installed server for that host. No action enables lingering or changes SSH authentication policy.

## Binary compatibility

Release servers are built on Debian 12 for x86_64 and aarch64. Use Debian 12 or a compatible glibc 2.36+ system with systemd user services. Alpine/musl and non-systemd installations are outside the initial release targets.
