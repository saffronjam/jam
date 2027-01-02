# macOS · Settings load warnings

Project `settings-load` follows the user's 2 January request. Compare the existing macOS [feedback.warning](../../../macos/feedback/warning.png) at `2f0b007` with the [Linux result](linux.md) from `68a8b34`. Swift syntax and isolated reload logic passed on Linux. Native verification needs a Mac.

- [ ] **Unknown settings** (`settings-compatibility`). Run `CFG-023`. Confirm that changing a preference and saving through the Mac editor preserves an unknown top-level option and table.
- [ ] **Load error** (`settings-warning`). Run `CFG-024` and capture `feedback.settings-warning`. Compare with [Linux](../../../linux/feedback/settings-warning.png). Check Details, Copy and dismissal. Leave the file invalid across several reloads and verify the toast stays dismissed. Correct the file, repeat the error and check it appears again without moving the terminal.
