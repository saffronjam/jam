# Desktop validation

Run commands from the repository root. Start with a scenario ID for local work.

| Command | Scope |
| --- | --- |
| `just verify LAYOUT-003 RECOVERY-008` | Only the named installed application journeys |
| `just verify TERM-003 TERM-005` | Selected real PTY and daemon capture tests |
| `just test native` | Native GTK or AppKit tests, including delivery states |
| `just test core` | Rust core, client, CLI, scripts and macOS model tests |
| `just e2e-harness` | Driver infrastructure, failure handling and coverage |
| `just test desktop` | All installed desktop journeys on this host |
| `just verify` | Local workspace checks, harness, native controls and installed journeys |

## Coverage and failure policy

Run `(cd e2e && python3 -m jam_e2e.coverage)` to list the expected behavior, assertions,
scenario IDs and test suite for each guarantee. Edit `e2e/coverage.json` alongside the
executable checks. Each ID must have one owner. A behavior can involve multiple suites.
PTY test IDs come from named Rust integration tests in `crates/jam/tests/persistence.rs`.
Each one uses the real daemon and a fresh shell. Native tests on both platforms consume
`e2e/task-states.json`, `e2e/shortcut-states.json` and `e2e/git-summaries.json`.
Both runners check that every case ran exactly once. A focused native ID runs the
containing native suite. Git cases also compare the summaries with a real daemon
reading temporary repositories through the GitHub and GitLab CLI fixtures.

Installed journeys live in `e2e/jam_e2e/cases.py`. They exercise real input and inspect
the resulting window, terminal, OS, server and filesystem. Each case gets private
configuration, state, credentials, repository, daemon and socket. Only the test supervisor
owns their lifecycle. Keep retries inside observation loops. Replaying a click or typing
can mask dropped input. Missing dependencies, timeouts, skips, unexpected passes and
cleanup failures fail validation.

The Check workflow runs on pull requests, pushes to main and manual dispatch.
The release workflow pins its own source revision and verifies production packages.
The desktop jobs check the same revision and consume signed test releases from that run.
`scripts/e2e/release_fixtures.py` compiles the desktop and server variants independently.
The packaging step verifies their identities and signs the installations. Linux runs 14
desktop batches and macOS runs 24. The planner distributes the 37 SSH journeys
across the Mac batches so each starts at most two guests. Remote upgrades get
a batch with no other guest. The planner balances the rest by measured time
on each platform. Mac tests that read pixels share a Tesseract installation
when they fit within the average batch time. New cases use their steps and guest
requirements until measured.
Standalone input and stock release checks run while the apps build. Each platform
runs its SSH transport and dependency checks alongside the desktop batches.
Reconciliation compares every shard's XML with its planned IDs, platform, producer and
source revision. A selected local run cannot supply complete CI evidence.

The validation summary shows the longest dependency path, elapsed span and combined runner time.
The reconciliation summary lists the ten slowest journeys per platform, the longest
batch and the total time spent in installed-app cases, including setup and teardown.
The 15-minute budget includes setup and artifact transfer. Scheduling gaps are excluded.
Recreate the summary for this workflow with `python3 scripts/ci_timing.py RUN_ID`.

To refresh `e2e/desktop-seconds.csv`, download the desktop acceptance artifacts
from recent Check runs into separate directories. Pass those directories to
`PYTHONPATH=e2e python3 -m jam_e2e.timings build/run-a build/run-b`.
The table uses median seconds from successful cases, including setup and teardown.
It affects scheduling only. The catalog determines which cases must pass.

## Linux

Use rootless Podman, Python 3.11+, uv, the pinned Rust toolchain, OpenSSL and curl.
The GTK tests use Xvfb and D-Bus. On Atomic desktops the runner uses a containerized GTK SDK.
The installed app runs under KWin with a private Wayland display, the pinned KDE
AT-SPI driver and Mesa software Vulkan. The local script prepares the KDE checkout.
Set `CONTAINERS_STORAGE_CONF` for a separate Podman store.

Local-only cases build the working tree. Remote and update cases run the same release
builder as CI in rootless containers. They use the current Git commit and reuse signed
packages only for the same revision and trust keys.
To test existing fixtures, set `JAM_UI_INSTALLATION` to the installation root,
`JAM_UI_REMOTE_ARCHIVE` to the x86-64 server, `JAM_UI_SERVERS` to its server directory
and `JAM_UI_RELEASES` to the release tree. Supply other server versions through
`JAM_UI_REMOTE_{PREVIOUS,NEXT,LIMITED,INCOMPATIBLE,LEGACY}_ARCHIVE` as required.

Each remote case gets a fresh systemd and OpenSSH container. The desktop can request
one disposable peer by sending an ephemeral public key through a Unix socket.
The host owns Podman and removes the peer when the connection closes.
Remote usage tests forward the test HTTPS endpoint over SSH.

## macOS

Use the repository SDK, a graphical session, Tesseract with English data and
QEMU for SSH cases. Allow Accessibility, event delivery and Screen Recording
for the runner. The driver reads the owned process through macOS Accessibility
and sends keyboard and pointer events through WindowServer. Check the session
before preparing any fixtures.

```sh
PYTHONPATH=e2e uv run --project e2e --locked python -c 'from jam_e2e.macos import preflight; preflight()'
```

Set `JAM_UI_INSTALLATION` to the application bundle and `JAM_UI_FIXTURE_BUNDLE` to the
matching manifest for service and upgrade cases. Without an explicit installation,
the runner builds the local app. Use a disposable login for physical input and display
tests. They change focus, input sources and display scale, then restore them.

CI boots the pinned Debian image once alongside compilation and takes a snapshot
before the first SSH connection. The snapshot contains a disposable fixture key
and stays within the run as a one-day artifact. Each Mac runner verifies the image
digest and QEMU version before restoring it. Each test gets a new writable copy
and loopback port. The macOS SSH transport job runs two isolated guests at a
time with the optional `transport` dependencies. Only one suite drives the
desktop. Local batches overlap guest boot with the first local checks.
A focused test can boot directly. Local templates live only for the test process.
The desktop batches share Swift observers compiled during guest boot. Each
runner checks the source digest before using a helper. Local tests compile
each requested observer once per process.

## Fixture contract

`e2e/fixtures/prepare_trust.py` creates a short-lived CA and update signing key.
Only builds with the fixture-services feature trust them. Keep TLS, checksums,
architecture, build identity and signature verification active in test builds.
The release workflow uses the production trust configuration.

`e2e/fixtures/build_bundle.py` combines the trust directory with compiled releases
and optional SSH resources. Its schema 1 manifest maps recipe names to environment,
setup commands, supervised services with readiness files and post-start commands.
Arguments are expanded directly, without a shell. Setup and observation each use their own SSH control socket. Jam opens its own
connections to the peer. Recipes cannot replace the private
profile or socket. See `.github/workflows/e2e-desktop.yml` for the exact inputs.
Inspect the individual test folder under `e2e/artifacts` for failure evidence.

## Physical Linux measurements

To measure an installed build on a physical Linux GPU, run
`e2e/native/linux/measure-terminal /path/to/bin /path/to/results`. It uses
Mutter, PipeWire, WirePlumber, GStreamer, AT-SPI, Python GI and Pillow. Pass
`--kwin` before the paths to run Jam on KWin nested inside the capture desktop.
The probe measures 80 keystrokes and 80 warm tab clicks against actual
composited pixels and records idle CPU and RSS with one and sixteen visible
panes. The results directory contains the individual timings and screenshots.

Use `--input-queue` to check key and paste ordering while 1,600 layout notifications arrive
with the private daemon paused. The probe reads the resulting bytes from the terminal.

Use `--layout-motion` before the paths to check inline workspace and tab rename,
row height and focus during editing, the rendered worktree guides,
horizontal and nested vertical pane closures, keyboard focus after closing,
workspace placement during creation, and the movement of neighbouring rows
when worktrees, workspaces and machines are added or removed. A held pointer
drag also checks worktree and workspace-group insertion, reversals, cancellation
and the stationary machine headings. The normal run saves the worktree drag as a GIF.
Add `--reduced-motion` after `--layout-motion` to check immediate resizing
on the private GNOME desktop. Use `--tab-strip` in place of `--layout-motion` for the focused
first-click, overflow, reorder, and warning-alignment checks. It also accepts `--reduced-motion`.
