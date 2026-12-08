# Jam design references

Open [the macOS gallery](macos/index.html) in a browser to search by case, action, or design note. It works offline on Linux and macOS. Agents can also read the [case manifest](macos/manifest.json) and open an individual PNG, such as [the selected Tint menu](macos/menus/tint-selected.png).

The first reference uses Jam v0.0.17. Each case records its source, dimensions, appearance, actions, image checksum, macOS build and SDK. Notes point out known release defects and describe the intended behavior. Previous generations are available in Git.

## Get a saved screenshot

```sh
just design get menus.chip --platform macos
```

The command prints the absolute path to the saved PNG on one line. An agent can pass it directly to its image viewer on Linux or macOS. Lookup works offline and requires only the checkout, Python and just. Use `just design list --group menus` to discover case IDs.

## Capture and compare

```sh
just design list
just design capture --platform macos
just design capture --platform macos --case menus.tint-selected
just design check --platform macos --group previews
```

A capture replaces the current PNGs at stable paths. A full capture also removes retired cases. A filtered capture preserves the other images and their metadata. The script publishes the gallery and manifest together after the entire selection succeeds. A check renders fresh images in temporary directories, compares decoded pixels and reports changed case IDs. The comparator decodes sRGB pixels and allows a narrow blinking caret. Cases with a documented `motion` field also allow up to 480 moving pixels at 2×. A color-channel difference of 12 or less is ignored.

For macOS, use a logged-in 2× display with at least 1400 × 760 usable points for the full gallery. Leave focus with the capture app while it runs. The runner needs Python 3.11+, the SDK pinned by Jam and the installed release recorded in the platform adapter. Set `JAM_DESIGN_APP` to select another copy of that release. Capture uses only Jam's own windows. No desktop recording permission, SSH host or agent account is required.

## Add a case

Add a TOML file under `scripts/design/cases/<group>/<name>.toml`. Its path determines the stable ID and PNG path. For example, the following file would be `scripts/design/cases/menus/blue-workspace.toml`.

```toml
title = "Workspace with Blue selected"
actions = ["tint #6EA1E6", "menu jam", "submenu Tint"]
panels = 2
```

Run `just design capture --case menus.blue-workspace` to add it to the gallery. Use existing cases for action examples. `sheet`, `popover` and `panels` declare the expected native surfaces. `theme`, `scheme`, `width` and `height` override the 1200 × 760 point Midnight/dark baseline. Use `position = "top"` or `"bottom"` when a popover needs a screen edge to fit within the captured window. Use `note` for a design decision or known defect.

## Sources and platforms

- **shipped** runs a private copy of the installed app using its bundled offline preview.
- **native** runs the shipped app against disposable local terminal sessions. A fixture shell writes known text and colors without reading shell startup files.
- **fixture** builds the release tag's Swift UI with controlled service responses. It opens the real window scene, sheets, popovers and child menu panels. Its service boundary cannot launch a daemon or contact providers. Screenshots use the system compositor at 2×. Source, Markdown, comparison and video cases wait for the corresponding native renderer to finish.

Shared inputs live in `scripts/design/fixtures/`. Platform-specific capture and input handling live in `scripts/design/platforms/macos/`. Add an adapter in `scripts/design/platforms/<platform>/adapter.py` to support a new platform. The command discovers adapters and cases automatically. A new interaction primitive belongs in the relevant adapter. Existing interactions can be combined entirely in TOML.
