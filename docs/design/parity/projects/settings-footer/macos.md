# macOS · Settings footer warnings

For project `settings-footer` the user chose the same row as Cancel and Save on 2 January. Compare the [Linux references](linux.md) from `d6bd90f` with the Mac editor in `apps/macos/Sources/Jam/AppSettings.swift` at `fbe81ab`. Keep [load warnings](../settings-load/macos.md) in the workspace toast.

- [ ] **Footer layout** (`settings-footer`). Move the save error from above the actions and the external edit warning from below the heading into a single slot. Align the icon with the left edge of the settings content. Center the message vertically with Cancel and Save. Compare with [settings.integrations-javascript](../../../linux/settings/integrations-javascript.png). Check that narrow windows wrap the message and the buttons stay anchored at bottom right.
- [ ] **Write failure** ([settings.save-error](../../../linux/settings/save-error.png)). Toggle Allow JavaScript in a disposable profile. Deny writes, click Save and check for a muted warning triangle and “Could not save settings. Permission denied.” Keep the draft and both buttons active. Restore access and retry without reopening Settings.
- [ ] **External edit** ([settings.conflict](../../../linux/settings/conflict.png)). Change the file outside the editor with a draft open. Show one orange warning reading “Settings changed elsewhere. Reopen Settings before saving.” Keep the draft visible, disable Save and leave Cancel active. Run `CFG-022` and `MULTI-002` to check the newer settings survive.

The capture fixture uses the existing Save error and Conflict sample states. After implementing the footer on a Mac, capture both pending cases and compare them with Linux. Verify the actions in the live editor before checking off the tasks.
