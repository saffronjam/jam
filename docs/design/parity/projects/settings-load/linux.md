# Linux · Settings load warnings

Project `settings-load` follows the user's 2 January request to replace the full-width blue bar with Jam’s warning toast. Compare the macOS [feedback.warning](../../../macos/feedback/warning.png) reference at `2f0b007` with the Linux changes in `68a8b34`. See the [macOS checklist](macos.md).

- [x] **Unknown settings** (`settings-compatibility`). `CFG-023` loaded an unfamiliar option and table alongside a known preference. Both survived changing the preference and saving.
- [x] **Load error** (`settings-warning`). [feedback.settings-warning](../../../linux/feedback/settings-warning.png) uses the bottom-right toast. `CFG-024` expanded Details, dismissed the warning and ran a terminal command. A separate pointer check confirmed the terminal kept its bounds and that correcting the file cleared the warning.

The [Settings footer](../settings-footer/linux.md) reports save errors, external edits and failures to open the settings file inside the dialog.
