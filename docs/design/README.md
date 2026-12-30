# Jam design references

Browse the [Linux gallery](linux/index.html) or the [macOS gallery](macos/index.html). Both work offline. In Jam, Control-click `docs/design/linux/index.html` or `docs/design/macos/index.html` in terminal output to open a gallery in Formatted view. Search by case, action, or design note. The same case IDs identify corresponding states across desktops.

The [30 December comparison](desktop-parity-2026-12-30.md) covers 133 pairs, with changes since the earlier galleries and differences between the desktops. Open the [comparison viewer](desktop-parity-2026-12-30.html#debug.worktrees) in a browser to see the same case side by side or drag the overlay slider. It works offline and uses the PNGs in this checkout.

Open the [A/B review](parity/index.html) in a browser to choose which design to keep. View switches examples for the same decision. Click an image for full size. The browser keeps a local draft. **Save answers** downloads a JSON file for handoff, and **Load answers** reopens it.

Use [parity projects](parity/projects/README.md) to pick up saved decisions for your platform and record what you verified.

The [original design review](desktop-parity-review.md) records the decisions for the first 112 pairs.

The original reviewed galleries and toolchain are preserved in Git at `5a54ee60f2790e5679c65bb2e479623bc2647852`. The original Linux reference is the GTK desktop from commit `478377812f2973598017685a64470e4dec844e4e`. The original macOS reference was Jam v0.0.17. The [Linux manifest](linux/manifest.json) and [macOS manifest](macos/manifest.json) record the source revision, screenshot dimensions, appearance, actions, checksums and capture environment.

## Get a saved screenshot

```sh
just design get menus.chip --platform linux
just design get menus.chip --platform macos
```

The command prints the absolute path to the saved PNG on one line. An agent can pass it directly to its image viewer on Linux or macOS. Lookup works offline and requires only the checkout, Python and just. Use `just design list --group menus` to discover case IDs.

## Refresh changed designs

Mark the cases affected by a visible change in the same commit as the change. Marks are per platform and can be created on either desktop. Run these commands on your Mac to see the reasons and refresh the pending cases from the checked-out commit.

```sh
just design mark-stale --platform macos --case workspaces.find --reason "Show the selected terminal match"
just design list --platform macos --stale
just design capture --platform macos --stale
```

Use `--group settings` to select a group. With capture, `--stale` limits the selection further. An empty queue skips the build. Successful captures publish new images and clear the corresponding flags together. Each gallery card records the commit that supplied its image. A fresh capture still needs visual review.

For new cases, run `mark-stale` on both platforms. Each gallery lists first captures as pending until that platform renders its own images. The `--stale` queue includes these cases. Use `--group debug` to review the UI Debug panel, including the collapsed view, each tab, filtered dialog lists and the ends of long lists.

## Capture and compare

```sh
just design list
just design capture --platform linux
just design check --platform linux
just design capture --platform macos
just design capture --platform macos --case menus.tint-selected
just design check --platform macos --group previews
```

A capture replaces the current PNGs at stable paths. A full capture also removes retired cases. A filtered capture preserves the other images and their metadata. The script publishes the gallery and manifest together after the entire selection succeeds. A check renders fresh images in temporary directories, compares decoded pixels and reports changed case IDs. The macOS comparator decodes sRGB pixels and allows a narrow blinking caret. Cases with a documented `motion` field also allow up to 480 moving pixels at 2×. A color-channel difference of 12 or less is ignored.

For Linux, install rootless Podman and the Rust toolchain named in the reference commit. The first capture builds a Fedora 42 image, prepares the pinned Zig toolchain and builds Jam from a Git archive of the reference. Set `JAM_BOOTSTRAP_CACHE` to reuse an existing project Zig cache. Build artifacts live under `build/design-linux/`. Each case starts a private 2× Xvfb display with xcompmgr, a D-Bus session and a Jam daemon in a container with networking disabled. The fixture shell writes known text into live terminals. The GTK host uses the shared service data to present menus, dialogs and transient states. Capture and check leave the user's desktop and workspaces available throughout. The Linux check uses Python Pillow and compares decoded pixels. In `agents.close`, Cairo sometimes clips the top pixel row of the closing quotation mark. The comparison allows that row inside the glyph’s nine-pixel width. All other pixels must match exactly.

Capture builds a private checkout of the selected commit. Reproducing the historical tagged macOS reference uses the matching installed release. For macOS, use a logged-in 2× display with at least 1400 × 760 usable points for the full gallery. Leave focus with the capture app while it runs. The runner needs Python 3.11+, the SDK pinned by Jam and the project build tools. Set `JAM_DESIGN_APP` to select another copy of that release. Capture uses only Jam's own windows. No desktop recording permission, SSH host or agent account is required.

On Macs with several Python versions, make sure `python3` on `PATH` resolves to Python 3.11 or newer for both the runner and packaging. With a shared `JAM_BOOTSTRAP_CACHE`, include `$JAM_BOOTSTRAP_CACHE/zig` on `PATH`. If needed, select the pinned SDK explicitly with `export SDKROOT="$(xcrun --sdk macosx26.5 --show-sdk-path)"`.

## Add a case

Add a TOML file under `scripts/design/cases/<group>/<name>.toml`. Its path determines the stable ID and PNG path. For example, the following file would be `scripts/design/cases/menus/blue-workspace.toml`.

```toml
title = "Workspace with Blue selected"
actions = ["tint #6EA1E6", "menu jam", "submenu Tint"]
panels = 2
```

Run `just design capture --case menus.blue-workspace` to add it to the gallery. Use existing cases for action examples. `sheet`, `popover` and `panels` declare the expected native surfaces. `theme`, `scheme`, `width` and `height` override the 1200 × 760 point Midnight/dark baseline. Use `position = "top"` or `"bottom"` when a popover needs a screen edge to fit within the captured window. Use `note` for a design decision or known defect.

## Sources and platforms

On macOS the source field has the following meanings.

- **shipped** runs a private copy of the installed app using its bundled offline preview.
- **native** runs the shipped app against disposable local terminal sessions. A fixture shell writes known text and colors without reading shell startup files.
- **fixture** builds the recorded revision’s Swift UI with controlled service responses. It opens the real window scene, sheets, popovers and child menu panels. Its service boundary cannot launch a daemon or contact providers. Screenshots use the system compositor at 2×. Source, Markdown, comparison and video cases wait for the corresponding native renderer to finish.

Shared inputs live in `scripts/design/fixtures/`. Platform-specific capture and input handling live in `scripts/design/platforms/linux/` and `scripts/design/platforms/macos/`. Add an adapter in `scripts/design/platforms/<platform>/adapter.py` to support a new platform. The command discovers adapters and cases automatically. A new interaction primitive belongs in the relevant adapter. Existing interactions can be combined entirely in TOML.
