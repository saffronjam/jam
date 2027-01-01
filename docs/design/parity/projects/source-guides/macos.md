# macOS · Source previews

Project `source-guides` follows the user's choice of B in the 31 December Linux YAML review. Compare with [Linux](linux.md) at `e64f625`. This replaces the [earlier spacing preference](../jam-parity-2026-12-30/linux.md) (`preview-text`).

The Swift implementation and screenshot fixture use the shared Rust layout. Linux checks covered Swift syntax and the Rust callback. AppKit rendering and interaction still need a Mac. Run `just design capture --platform macos --stale` on a Mac with a 2× display and check the new captures.

- [ ] **Source layout** (`source-guides`). Compare `previews.yaml`, `previews.text` and `previews.expanded` with [nested YAML](../../../linux/previews/yaml.png) and the Linux source views. Follow the guides from `limits` to `containers`. Check the distinct parent color and that wrapped lines get one number. Run the streaming source test to check line numbers across page changes.
- [ ] **Text size** (`source-size`). In `previews.raw`, check the 15 px default and the 12–20 px menu. Choose 18 px, expand, change to 14 px and close. Confirm the drawer stays at 18 px. Check the first visible line and selection while scrolling.
- [ ] **Toolbar modes** (`source-modes`). Switch Markdown between Raw and Formatted. Open the split comparison in `previews.diff`. Verify the size menu disappears in both formatted content and the split comparison, and the filename and close button remain legible.
- [ ] **Systemd services** (`source-service`). Both desktops now use INI highlighting for `.service` files. On a Mac, open a service file in the drawer and expand it. In light and dark mode, check that `[Service]`, `ExecStart`, its value and a `#` comment have distinct colors. A wrapped command should have one line number. Verified on Linux in both views and themes.
