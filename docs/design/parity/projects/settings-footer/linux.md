# Linux · Settings footer warnings

For project `settings-footer` the user chose the same row as Cancel and Save on 2 January. The editor at `fbe81ab` used a banner. The Linux implementation and capture cases are in `d6bd90f`. See the [macOS checklist](macos.md).

- [x] **Footer layout** (`settings-footer`). Compared both notices with [settings.integrations-javascript](../../../linux/settings/integrations-javascript.png). The dialog above the footer stayed pixel-identical. Cancel and Save kept their positions and sizes in dark and light appearances, including when the conflict message wrapped at a window width of 780 px.
- [x] **Write failure** ([settings.save-error](../../../linux/settings/save-error.png)). Enabled Allow JavaScript and denied writes in a disposable profile. The draft stayed visible with a muted warning. Restored access and saved the same draft successfully.
- [x] **External edit** ([settings.conflict](../../../linux/settings/conflict.png)). Edited the file outside Settings. The orange notice appeared and Save became disabled. `CFG-022` and `MULTI-002` passed for a file edit and a second client saving changes.

[Load warnings](../settings-load/linux.md) still use the workspace toast.
