# macOS · Source previews

Project `source-guides` follows the user's choice of B in the 31 December Linux YAML review. Compare with [Linux](linux.md) at `e64f625`. This replaces the [earlier spacing preference](../jam-parity-2026-12-30/linux.md) (`preview-text`).

The macOS build at `478ad86` uses the shared Rust layout. The [macOS gallery](../../../macos/index.html) shows the results at 2× scale using the capture script at `e75ce86`. The native preview suite exercises the drawer and expanded window with a private daemon.

- [x] **Source layout** (`source-guides`). Compared [nested YAML](../../../macos/previews/yaml.png), [Swift](../../../macos/previews/text.png) and [expanded Swift](../../../macos/previews/expanded.png) with Linux. Guides connect `limits` to `containers`, parent keys have a distinct color and only the first fragment gets a number. The streaming test checks line numbers, the first visible line and selection while reading 11,000 lines in both directions.
- [x] **Text size** (`source-size`). [Raw Markdown](../../../macos/previews/raw.png) starts at 15 px. The native test opened the 12–20 px menu, chose 18 px, expanded at 18 px and chose 14 px in the sheet. Closing left the drawer at 18 px.
- [x] **Toolbar modes** (`source-modes`). Switched between Raw and Formatted and opened the Git comparison. [Formatted Markdown](../../../macos/previews/markdown.png) and the [split diff](../../../macos/previews/diff.png) hide the source size menu and keep the filename and Close visible. [Formatted HTML](../../../macos/previews/html.png) has its own page zoom. In a narrow Mac drawer the mode picker moves below the filename and buttons.
- [x] **Systemd services** (`source-service`). Opened and expanded a `.service` file in light and dark mode. The `checkServicePreview` test checks four distinct colors for the section, comment, `ExecStart` and value. The wrapped command has one line number, matching the prior Linux check in both views and themes.
