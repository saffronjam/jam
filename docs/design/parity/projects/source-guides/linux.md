# Linux · Source previews

In the 31 December review, the user chose B from the Linux YAML examples. Project `source-guides` supersedes the [earlier source spacing choice](../jam-parity-2026-12-30/linux.md) (`preview-text`). The reference is [nested YAML](../../../linux/previews/yaml.png) from `e64f625`. Use the same fixture for [macOS](macos.md).

- [x] **Source layout** (`source-guides`). Inspected `previews.yaml`, `previews.text` and `previews.expanded`. The first line clears the header. Wrapped Swift lines have a single number. In YAML, guides lead from `limits` to `containers` and parent keys use a distinct color.
- [x] **Text size** (`source-size`). In `previews.raw`, the menu starts at 15 px. In the installed app, `PREVIEW-002` changed the drawer to 18 px and the expanded view to 14 px. Closing the sheet restored the drawer at 18 px. `PREVIEW-003` and `PREVIEW-004` exercised line links and scrolling in both directions.
- [x] **Toolbar modes** (`source-modes`). Inspected filenames and actions in `previews.markdown`, `previews.html`, `previews.csv`, `previews.delimiter`, `previews.find` and `previews.diff`. Formatted HTML keeps page zoom. Only source views show the text size menu. `PREVIEW-015` switched a large CSV between table and source. `PREVIEW-011` and `PREVIEW-012` checked Git previews.

All ten Linux captures from `e64f625` passed a second render with `just design check`.
