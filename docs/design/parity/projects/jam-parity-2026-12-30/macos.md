# macOS · desktop review of 30 December 2026

Project `jam-parity-2026-12-30` uses the saved answers to the [A/B review](../../index.html) at `0f5894859ff486f1819cb7fe95e787f8af0fd030`. The viewer follows the latest galleries. Use Git at that revision for the original screenshots.

Compare the [Linux reference](../../../linux/index.html) with the [macOS gallery](../../../macos/index.html). The platform next to each decision ID is the chosen reference. The instructions include the reviewer’s exceptions. Check each outcome on macOS and add test or screenshot evidence before closing it.

The [Linux checklist](linux.md) covers the other platform. The 133 Mac captures are in `e33adb5` with nine cases refreshed in `2f003b8`. The Mac build, native tests and five UI suites passed on `e17cfeb`, including live divider resizing and WebM playback.

## UI Debug

- [x] **UI Debug · Workspace** (`debug-window`, Linux). Save UI debug mode in Settings. The sample replaces the workspace in the main window. Exit restores the live workspace. The capture checks for zero attached sheets and the controls suite checks sample isolation.
  Cases — `debug.worktrees`, `debug.collapsed`, `debug.panes`, `debug.window`, `debug.dialogs`, `debug.dialogs-agents`, `debug.dialogs-machines`, `debug.dialogs-machines-end`, `debug.dialogs-tools`, `debug.dialogs-usage`, `debug.dialogs-workspaces`, `debug.dialogs-workspaces-end`, `debug.upgrades`, `debug.upgrades-end`.
- [x] **UI Debug · Control panel** (`debug-panel`, Linux). Fit all five tabs inside the compact panel. Keep the dotted handle, collapse control and distinct Exit UI Debug button. The controls suite exercises both window sizes and every tab.
  Cases — `debug.worktrees`, `debug.panes`, `debug.window`, `debug.collapsed`.
- [x] **UI Debug · Disabled switch** (`debug-panes`, Linux). Dim the disabled switch as well as the Stack vertically label until Split pane is enabled.
  Cases — `debug.panes`.
- [x] **UI Debug · Preview links** (`debug-tools`, Linux). Show Preview links and Rename link in Tools. Use the same Preview links label in Panes and present the link list from either entry.
  Cases — `debug.dialogs-tools`, `debug.panes`.
- [x] **UI Debug · Visible dialog rows** (`debug-list`, Linux). Use compact rows and show a proportional scroll marker on long lists, including when scrolled to the bottom. Retain the Mac Keychain access example.
  Cases — `debug.dialogs`, `debug.dialogs-usage`, `debug.dialogs-machines`, `debug.dialogs-machines-end`, `debug.dialogs-workspaces`, `debug.dialogs-workspaces-end`.

## Pane layout and file preview

- [x] **File preview · Docked layout** (`preview-frame`, Linux). Open a file beside the terminals with matching insets, themed header, file icon and border. Drag the filename to a terminal or the edge of the workspace within the tab. Like Linux, offer reverse drops when at most one other terminal would remain beside the file. PaneLiftTests covers nested divider paths. The previews suite checks live resizing before and after mouse-up, reverse drops, cancellation, terminal order and file content.
  Cases — `previews.markdown`, `previews.text`, `previews.html`, `previews.csv`, `previews.image`, `previews.video`, `previews.pdf`, `previews.raw`, `previews.loading`, `previews.error`, `previews.unsupported`.
- [x] **File preview · Diff toolbar** (`preview-diff`, Linux). Keep the split icon while viewing changed text. Switch comparison on and off in the expanded viewer. The preview suite checks the Git comparison and return to the file.
  Cases — `previews.diff`.
- [x] **File preview · Unavailable content** (`preview-actions`, Linux). Leave Edit and Expand visible but inactive while loading and after an error or unsupported format. Keep Close usable.
  Cases — `previews.error`, `previews.loading`, `previews.unsupported`.
- [x] **File preview · CSV header** (`preview-csv`, Linux). Shorten the filename in the middle when space is tight. Show a checkmark for the current delimiter and a separate keyboard focus cue. Keep Raw and Formatted accessible.
  Cases — `previews.csv`, `previews.delimiter`.
- [x] **File preview · Video controls** (`preview-video`, macOS). Retain native playback with more compact inline controls. The preview suite plays and seeks in MP4 and MOV files.
  Cases — `previews.video`.
- [x] **Changes · Space for the diff** (`changes-width`, Linux). Reduce the list to about a quarter of the dialog at the reference size. Confirm line 8 fits in the working tree.
  Cases — `workspaces.changes`.
- [x] **Workspace · Pane headers** (`pane-header`, Linux). Tint headers using the selected theme. Use stronger text for the pane name than for the folder. Check a shell and an agent on dark and light backgrounds.
  Cases — `workspaces.overview`, `agents.working`, `agents.coordinator`, `agents.idle`, `agents.blocked`, `agents.done`, `agents.error`, `agents.recovery`, `workspaces.tabs`.
- [x] **Workspace · Narrow pane title** (`narrow-title`, Linux). Keep “Build jam” readable at the narrow reference width. Terminal text still wraps according to the actual grid.
  Cases — `appearance.narrow`, `workspaces.tab-overflow`.
- [x] **Workspace · Drag a pane** (`drag-pane`, Linux). Lift a terminal, expand the surviving pane and display the floating preview over the themed target. The capture requires the preview and active drop region.
  Cases — `workspaces.drag-pane`.
- [x] **Workspace · Rename** (`rename`, macOS). Leave the branch visible and fit the entire selected “jam” including its descender. The sidebar suite covers inline editing.
  Cases — `workspaces.rename-workspace`.
- [x] **Preview links · Overflow** (`chip-overflow`, Linux). Keep the shell name. Show four links and an active +4 when space permits, with the remaining four filling the popover. The header suite checks link interactions and layout.
  Cases — `chips.overflow-list`, `chips.overflow`.

## Workspaces, settings and menus

- [x] **Confirmations · Destructive actions** (`destructive`, Linux). Group workspaces by machine, name and path. Emphasize destructive actions and permanent loss. Keep Cancel safe. The controls suite cancels force deletion across all themes.
  Cases — `workspaces.force-delete`, `workspaces.delete-checkout`, `workspaces.close-batch`, `workspaces.close-group`, `agents.close`, `machines.server-restart`, `machines.ssh-inspection`.
- [x] **Dialogs · Background** (`dialog-backdrop`, macOS). Retain readable dimming behind sheets and add a subtle outline around them. Check the close group and checkout dialogs.
  Cases — `workspaces.close-group`, `agents.close`, `machines.add`, `settings.general`, `workspaces.palette`.
- [x] **Worktrees · Availability** (`worktree-availability`, Linux). Show New Worktree in an eligible checkout menu. Dim creation in a read-only repository’s palette. The capture exercises both states. Keep runtime checks for server support and repository readiness.
  Cases — `menus.worktree`, `workspaces.palette`.
- [x] **New Worktree · Start from** (`worktree-start`, macOS). Keep the inline HEAD field and apply the common sheet outline. The previews suite switches between new and existing branches.
  Cases — `workspaces.worktree-create`.
- [x] **Open Worktree · Checkout list** (`worktree-open`, macOS). Use the active theme for selection. Retain icons, Main beside the branch and the dialog outline. The worktree picker tests cover keyboard selection and unavailable rows.
  Cases — `workspaces.worktree-open`.
- [x] **Move worktree · Destination** (`worktree-move`, macOS). Omit the darker list container for a single destination. Keep the checkmark and themed selection.
  Cases — `workspaces.worktree-move`.
- [x] **Settings · Visible content** (`settings-height`, Linux). Give Settings more height and compact the navigation. Check the worktree example and keyboard rows at the reference size.
  Cases — `settings.general`, `settings.keyboard`, `settings.appearance`, `settings.agents`, `settings.coordination`, `settings.integrations`.
- [x] **Settings · Footer actions** (`settings-actions`, Linux). Provide a valid sample settings path and template result. Verify Settings File and Save are active. Real conflicts, loading and invalid templates still disable saving.
  Cases — `settings.general`, `settings.appearance`, `settings.keyboard`.
- [x] **Settings · Preview capabilities** (`integration-list`, Linux). Add WebM playback and the eighth capability row. Use the server capability and actual decoder support. The native tests check byte ranges. The previews suite plays a VP8 clip, seeks, verifies the playhead on expansion and returns the same player to the pane.
  Cases — `settings.integrations`.
- [x] **Menus · Disabled coordinator** (`coordinator-menu`, Linux). Remove the arrow and submenu if the coordinator is unavailable or no provider can run. Check the disabled row in `menus.workspace` and the enabled provider list in `menus.add-coordinator`.
  Cases — `menus.workspace`, `menus.add-coordinator`.
- [x] **Menus · Placement** (`menu-position`, Linux). Give the clicked label space. Open upward when the menu would run off the bottom and enough room exists above it. Check the tab, chip, workspace and machine menus.
  Cases — `menus.chip`, `menus.tab`, `menus.coordinator`, `menus.empty-sidebar`.

## Machines and updates

- [x] **Machines · SSH destination** (`machine-edit`, macOS). Show a labeled monospaced SSH destination below the editable name. The destination remains selectable and read-only.
  Cases — `machines.edit`.
- [x] **Local server · Details** (`server-details`, macOS). Align status, version and terminal count under the server title. Omit protocol and inline dividers. Keep errors and recovery actions visible.
  Cases — `machines.server-inspect`.
- [x] **Local server · Update options** (`server-update`, macOS). Keep deferred update and immediate update on the same row. Mark a restart that ends sessions in red.
  Cases — `machines.server-update`.
- [x] **Remote server · Upgrade warning** (`remote-upgrade`, macOS). Retain the terminal impact and available choices. Remove the extra instruction to connect to the current session.
  Cases — `machines.ssh-inspection`.
- [x] **SSH · Prompt placement** (`ssh-prompts`, macOS). Center the prompt, use separate headings for password and host trust, and present SSH details in a monospaced face. The controls suite submits a secure field.
  Cases — `machines.ssh-trust`, `machines.ssh-password`.
- [x] **Warnings · Placement** (`warnings`, macOS). Use the active theme’s menu surface for compact and expanded warnings. The warning tests cover long diagnostic text.
  Cases — `feedback.warning`, `feedback.warning-details`, `upgrades.interrupted`.
- [x] **Upgrades · Offline warning** (`upgrade-offline`, macOS). Keep the offline machine visible without the extra future-confirmation sentence. Use a high-contrast themed restart button. The fixture marks the same machine offline in the sidebar.
  Cases — `upgrades.consent`, `upgrades.recover`.

## Usage

- [x] **Usage · Details card** (`usage-card`, Linux). Anchor the outlined popover to the account that opened it. Increase the emphasis on period labels and dates. Check both providers.
  Cases — `usage.claude`, `usage.codex`, `usage.reset-confirm`, `usage.stale`.
- [x] **Usage · Stale data** (`usage-stale`, macOS). Preserve the clock and dimmed meters. Remove the last-known and reconnect messages. Keep reset actions unavailable when stale.
  Cases — `usage.stale`.
- [x] **Terminal · Workspace name** (`terminal-branch`, Linux). Initialize the private terminal fixture on main so Atlas has a branch line.
  Cases — `terminals.stacked`, `terminals.unicode`.
- [x] **Usage · One machine** (`usage-machine`, Linux). Use a single shared demo identity for both providers. Hide navigation with only one page. Keep it for genuinely separate accounts, even on a single machine.
  Cases — `terminals.unicode`, `terminals.stacked`.

## Mac verification after integrating the Linux branch

Verified on macOS at `478ad86` with the native header, controls and preview suites and the gallery captured at `e75ce86`. All 11 refreshed cases passed a second render with `just design check`.

- [x] **Copy feedback** ([`feedback.toast`](../../../macos/feedback/toast.png)). Copied a preview URL twice. The second copy restarts the dismissal timer. Frame captures of the toast show it sliding up and fading in, then reversing on dismissal. With Reduce Motion enabled in the isolated view it stays at the resting position.
- [x] **Inline video speed** ([`previews.video`](../../../macos/previews/video.png)). For MP4 and MOV, selected 0.25×, 0.5×, 1× and 2× in both inline players. Verified playback, pause, seek and the shared playback position through expansion. The capture waits for the video frame and the speed button to appear.
- [x] **Close project** ([`workspaces.close-project`](../../../macos/workspaces/close-project.png)). With only a live coordinator, “Close project?” lists just the project. With a checkout, [`workspaces.close-group`](../../../macos/workspaces/close-group.png) names both. Cancelled both dialogs and checked the coordinator remained live with no removal pending.

## HTML preview

- [x] **HTML zoom** ([`previews.html`](../../../macos/previews/html.png)). Matched the [Linux percentage menu](../../../linux/previews/html.png) from `9fdf685`. Verified all 12 levels from 25% through 300%, focused Command-plus, Command-minus and Command-0, and the switch to text size in Raw. Followed an image link and pressed Back at 125%. Expanded at 100%, chose 150% and closed the sheet. The drawer stayed at 125%.

## Keep each platform as it is

- **Workspace · Sidebar space** (`sidebar`). On Linux, the workspace tree starts at the top. Build server fits beside Connected. On macOS, the tree starts below the sidebar toggle. Server and branch names cut off sooner.
- **Workspace · Tab overflow** (`tab-overflow`). On Linux, at narrow width two full tabs fit, followed by part of Terminal 2. On macOS, at narrow width four full tabs fit, followed by part of the next tab.
