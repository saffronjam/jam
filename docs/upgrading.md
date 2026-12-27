# Upgrading Jam

The app bundle, CLI, and local daemon are distributed together. The app also carries a standalone Mac server for remote installation. A desktop app update preserves a separately managed Mac daemon and its live sessions. Linux servers are versioned separately and included in each release.

On Linux and macOS, go to **Settings → General**. When an update is available, **Upgrade…** replaces **Check for Updates…** beside the version number. Save any settings changes first. Choosing **Upgrade…** closes Settings and starts the same download and verification as **Upgrade available** in the toolbar. Cancelling returns you to the workspace.

## Command line

### Linux desktop

Download `Jam-x86_64.AppImage`, mark it executable, and open it. Keep the image in a directory you can write to. The AppImage includes its own CLI.

```sh
./Jam-x86_64.AppImage --cli upgrade --check
./Jam-x86_64.AppImage --cli upgrade
```

**Settings → General → Upgrade…**, the toolbar button, and the AppImage CLI all verify the signed image before asking to restart Jam and the listed servers. The update replaces the exact file you launched, including a renamed image in Downloads. Desktop shortcuts pointing to that path keep working. If Jam was open, the update reopens it after checking the new server.

The local server and its CLI run from a persistent directory under `$XDG_DATA_HOME/jam/appimage-servers` (by default `~/.local/share/jam/appimage-servers`). Closing Jam keeps the server and its terminals running. If you replace the AppImage yourself or upgrade from an older image that only replaced the desktop, open **Machines → Local → Update Server**. Choose **Update When Sessions End** to defer interruption. An independently installed server requires an explicit takeover.

### macOS

After placing `Jam.app` in `~/Applications`, install its CLI:

```sh
~/Applications/Jam.app/Contents/Resources/bin/jam install-cli
```

Ensure `~/.local/bin` is on your shell's PATH. The symlink continues to work when Jam replaces its app bundle. Installation refuses to replace an unrelated existing command.

### Checking and applying an update

```sh
jam upgrade --check         # Read-only release check
jam upgrade --check --json  # Structured output for scripts
jam upgrade                 # Stage, verify, confirm interruptions, apply
jam update                  # Alias for upgrade
```

`--yes` explicitly approves the interruptions for unattended upgrades. Without it, noninteractive use cannot approve stopping work. Development checkouts are not self-updated.

## In the app

Automatic checks run shortly after launch when due, then wait a day after a successful check. Choose **Jam → Check for Updates…** or use **Settings → General** to check immediately. Automatic checks can be disabled in General settings.

When Jam finds an update, **Upgrade available** appears in the top toolbar. Click it to download and verify the update before confirming the restart. Open its arrow menu and choose **Skip This Version** to hide the update until a newer release appears or you check manually.

If an upgrade was interrupted, Jam offers recovery with fresh confirmation. Recovery does not reuse earlier permission to upgrade remote machines.

## What restarts

The AppImage, macOS, and server upgrade transactions download and verify all required artifacts before asking to interrupt work. Confirmation identifies affected sessions and machines. The application and affected daemons restart; layouts, working directories, and resumable agent conversations are restored. Cancelled and intentionally paused work stays paused. Ordinary running shell commands can end during a daemon restart.

If sessions change after confirmation, Jam refuses stale approval. Installation failures retain diagnostics and restore the previous local installation when safe. Remote failures are tracked separately because several machines cannot be updated as one atomic transaction. Offline machines stay pending and require fresh confirmation when they return.

## Diagnosing a stopped conversation

The upgrade journal lists the pane IDs approved to restart. On macOS, look in
`~/Library/Application Support/Jam/upgrades/apply-*/journal.json`. A Linux
server keeps its pre-upgrade layout and coordination records in
`~/.local/share/jam/servers/checkpoint-*/`. Match the pane ID across both.

For restoration warnings, use `journalctl --user -u jamd.service` on a
systemd machine or read `~/Library/Application Support/Jam/jamd.log` on macOS.
A pane with `reason=no_registered_conversation` had reported an agent in the
terminal, but Jam had no saved conversation to resume. Client connection
warnings appear in Console under subsystem `dev.saffronjam.jam`, category `remote`.

## Client and server versions

A client never installs its older bundled server over a newer remote. It must upgrade itself before connecting to that machine. If a suitable client release is unavailable, the remote remains unchanged. Protocol compatibility and source fingerprints do not determine version ordering.

Servers without release metadata require an explicit migration. Stop legacy development daemons deliberately before moving to a managed release installation; ordinary reconnect does not perform this migration.

## Release authenticity

The updater verifies an Ed25519 signature against the public key embedded in Jam, then verifies artifact sizes and SHA-256 digests. macOS app signing is checked independently. Initial releases use ad-hoc signatures, so Apple notarization is not provided yet.

See the [release workflow](../.github/workflows/release.yml) and [dependency notices](dependencies.md) for packaging details.

After a successful desktop upgrade, choose **Open Release Notes** in the
confirmation notification to read that version's GitHub release.

After a successful upgrade, Jam retires older verified download stages. It keeps the installed version, newer downloads, stages awaiting confirmation, and artifacts needed for pending remote upgrades or recovery. Completed transactions keep their signed release metadata and logs. AppImage transactions keep the signed image itself for verification. To inspect existing leftovers, run `jam upgrade --cleanup --dry-run --json`. Run `jam upgrade --cleanup` to apply the same policy.
