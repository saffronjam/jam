# Linux · desktop review of 30 December 2026

Project `jam-parity-2026-12-30` uses the saved answers to the [A/B review](../../index.html) at `0f5894859ff486f1819cb7fe95e787f8af0fd030`. The viewer follows the latest galleries. Use Git at that revision for the original screenshots.

Compare the [macOS reference](../../../macos/index.html) with the [Linux gallery](../../../linux/index.html). The platform next to each decision ID is the chosen reference. The instructions include the reviewer’s exceptions. Check each outcome on Linux and add test or screenshot evidence before closing it.

Start with the [Mac implementation notes](macos.md) for updated examples. Keep the existing Linux design for decisions won by Linux unless a task below refines it. Recheck availability against real server capabilities and matching data.

## Linux verification

The first [Linux gallery](../../../linux/index.html) pass recorded 124 cases at `8927dde`, two path fixes at `3fb0758` and eight upgrade cases at `49e1238`. The review used the [Mac gallery](../../../macos/index.html) from `14f99fb`. Both checklists together account for all 70 decisions, including the two intentional platform differences below.

All 45 native tests passed. `just design check --platform linux` reproduced all 134 captures. The installed app ran in an isolated Wayland session. Additional keyboard, pointer, accessibility and theme checks used disposable GTK sessions with the gallery fixtures. Machine and upgrade checks used fixture services and did not restart a live server or install an update.

### Follow-up on dialog hierarchy, UI Debug and HTML previews

The follow-up refreshed 50 Linux cases at `1fba41e` and `9fdf685`. All 48 native tests passed. The gallery checks reproduced all 134 cases, including a separate recheck of the five revised captures.

- Compared [Open Remote Workspace](../../../linux/workspaces/open-folder.png) and [server takeover](../../../linux/machines/server-takeover.png) with the matching Mac sheets. Forms use their footer actions and Escape for dismissal. Preview windows keep their close control. Tested folder path editing with a long server name, Cancel on the server prompts and deferred updates with active sessions.
- The installed app showed the [permanent deletion warning](../../../linux/workspaces/force-delete.png) below the checkout. After Cancel, `WT-012` verified the uncommitted file, layout and process IDs were unchanged.
- Compared the [UI Debug controls](../../../linux/debug/window.png) at `180ceb3` with the Mac reference. Changed the line count, selected GitLab, adjusted the sidebar width and reset the panel.
- Tested [HTML zoom](../../../linux/previews/html.png) in the installed app. `PREVIEW-002` checks that navigating back restores 125% and closing an expanded preview at 150% leaves the drawer at 125%.
- Measured four expansion and dismissal cycles with the 134-case gallery in an isolated 1680 × 1080 session. After `a45b5d9` and `e4c60a7`, the longest interval between paints on close fell from 49 to 34 ms with Cairo and from 254 to 84 ms with software Vulkan. The first Vulkan open still had a 423 ms pause. These are software-rendered measurements.

### Dialog actions

The button review at `5688010` and `5d99226` covered 31 Linux captures. Compare the enabled [Mac restart](../../../macos/machines/server-restart.png) with [Linux restart](../../../linux/machines/server-restart.png) for the destructive color. The [Mac takeover](../../../macos/machines/server-takeover.png) fixture has no preparation token. The [Linux takeover](../../../linux/machines/server-takeover.png) fixture has one, so its action is enabled.

- In disposable sessions, withheld the token and checked 50% opacity. With a token, the enabled fill stayed unchanged on hover and dimmed to 75% on press. The server update button used a regular style with zero terminals. With two terminals it showed the red restart action and the option to defer.
- Pressing Enter in [SSH inspection](../../../linux/machines/ssh-inspection.png) canceled the interrupting upgrade. Checked [Force Delete](../../../linux/workspaces/force-delete.png) and [Upgrade and Restart](../../../linux/upgrades/consent.png) in all four themes, light and dark.
- Linux uses the Mac contrast adjustment for white labels on accent buttons. Save in Settings and Create in New Worktree use the selection tint. Entering a new branch name enabled Create.

## UI Debug

- [x] **UI Debug · Control panel** (`debug-panel`, Linux). Retain the dotted handle and clear exit action. Slim the controls and tab padding a little. At the smallest size, all five tabs must remain readable. At 800 × 520 the handle, exit action and all five tab names fit. Checked the collapsed panel and four expanded pages.
  Cases — `debug.worktrees`, `debug.panes`, `debug.window`, `debug.collapsed`.
- [x] **UI Debug · Dialog names** (`debug-labels`, macOS). Use the destination dialog titles in the list, including Open Workspace and Workspace tint. Phrase confirmation entries as questions. Open each entry and match its title. The native UI Debug test opens every entry. Compared the list with the sheet headings, including Open Workspace, Workspace tint and both close questions.
  Cases — `debug.dialogs-workspaces-end`, `debug.dialogs-workspaces`, `debug.dialogs-machines-end`, `debug.dialogs-machines`, `debug.dialogs-agents`, `debug.dialogs-tools`.
- [x] **UI Debug · Upgrade selection** (`debug-upgrades`, macOS). Replace full-row selection color with a trailing checkmark. Change the state twice and verify there is exactly one check. The native test visits every upgrade state and counts one visible checkmark after each change.
  Cases — `debug.upgrades`, `debug.upgrades-end`.

## File preview

- [x] **File preview · Fit small images** (`preview-fit`, macOS). Keep a small image at its natural size in Fit. Large images must scale down, and 100% must still allow panning. The reference image matches Mac Fit dimensions. Native tests cover large images and panning. `PREVIEW-005` checked both viewer sizes.
  Cases — `previews.image`, `previews.image-actual-size`.
- [x] **File preview · Expanded view** (`preview-expanded`, macOS). Leave space around the expanded view. Dim the original pane without blurring the source or toolbar. Compared the inset, sharp toolbar and dimmed workspace for source and diff. `PREVIEW-016` filtered files and closed the comparison.
  Cases — `previews.expanded`, `previews.diff`.
- [x] **File preview · Missing file** (`preview-missing`, macOS). Use a compact missing-file message with a shortened path and no warning triangle. Keep the full path accessible. The missing file shows the shortened path and Reload. The tooltip retains the full path. Other errors keep their diagnostics.
  Cases — `previews.error`.
- [x] **File preview · Source spacing** (`preview-text`, macOS). Add a small inset above code and tighten line spacing. Check the same source at the same width for avoidable wrapping. Compared the Swift source and raw Markdown at the same drawer width. Swift lines fit and the first line clears the header.
  Cases — `previews.text`, `previews.expanded`, `previews.raw`.
  The [source preview review](../source-guides/linux.md) supersedes this spacing choice.
- [x] **File preview · Find in table** (`preview-find`, macOS). Use a compact search panel and select the query on opening. Step through results and keep the matched row visible. Stepped both directions on the highlighted Paris row. Toggling Ctrl+F reopened the selected query. `PREVIEW-015` found row 251 across table pages.
  Cases — `previews.find`.
- [x] **File preview · PDF width** (`preview-pdf`, macOS). Compare the same PDF in Fit at the same viewport. Match the slightly larger Mac page scale and visible chart area without forcing a fixed percentage. The chart fits at 48% on Linux and 47% on Mac. `PREVIEW-014` passed page changes, Find and independent zoom across expansion.
  Cases — `previews.pdf`.
- [x] **File preview · Video controls** (`preview-video`, macOS). Use compact, legible controls below the picture with play, seeking and skip controls. Avoid text over the image. Test play, pause and seeking with a bright frame. `PREVIEW-006` exercised play and pause with bright frames. Skipping forward and back updated elapsed time and kept the video paused.
  Cases — `previews.video`.

## Workspace

- [x] **Workspace · Rename** (`rename`, macOS). Keep the branch visible under the editor. Rename to “jam” and verify the full descender and selection are visible. The live workspace editor selected all of “jam” with the branch underneath. The descender stays inside the field.
  Cases — `workspaces.rename-workspace`.
- [x] **Workspace · Drag a tab** (`drag-tab`, macOS). Give the lifted tab a light outline. Preserve the existing Linux icon artwork and color. The lifted Development tab has a pale outline. Its provider icon and color match the resting tab.
  Cases — `workspaces.drag-tab`.
- [x] **Workspace · Git badges** (`git-counts`, macOS). Increase contrast on additions, deletions and the review link. Check that long branch names truncate before colliding with them. The child branch truncates before the counts. The parent keeps the underlined review number below its counts.
  Cases — `workspaces.git-review`.
- [x] **Workspace · Find in pane** (`pane-find`, macOS). Keep a stable width for the counter and select the query on opening. Compare the empty, match and no-match states. The counter and buttons stayed aligned for empty, 1/1 and 0/0. Reopening selected the query. `FIND-001` returned focus on Escape.
  Cases — `workspaces.find`, `workspaces.find-empty`, `workspaces.find-no-results`.
- [x] **Command palette · Order** (`palette`, macOS). Put Find Next, Find Previous and workspace commands first. Check Open Worktree fits before scrolling and that filtering still works. Open Worktree fits in the initial list. Filtering to split commands leaves two results. `PALETTE-001` verified cancellation and focus.
  Cases — `workspaces.palette`, `workspaces.palette-filtered`.
- [x] **Workspace · Opening** (`opening`, macOS). Show a small “Creating Atlas…” caption under the spinner with the real workspace name. The pending Atlas workspace shows its own name below the spinner.
  Cases — `workspaces.creating`.
- [x] **Workspace · Opening failed** (`open-error`, macOS). Place a small warning beside the detail and give Retry and Dismiss equal emphasis. Try both routes. Retried the failing Atlas checkout, then dismissed the error. Both controls use the same style.
  Cases — `workspaces.creation-error`.
- [x] **Workspace · Remote folder picker** (`remote-folder`, macOS). Put the server name beside the title, use compact rows and place the caret at the end of the editable path. Typing should append. The path opened with the caret at the end and no selection. Typing appended to the displayed remote path.
  Cases — `workspaces.open-folder`.
- [x] **Confirmations · Destructive actions** (`destructive`, Linux). Keep destructive actions red. Group affected workspaces and checkouts by machine, name and path. Show session and data loss accurately, including forced deletion. Check Cancel leaves everything intact. `CLOSE-002`, `CLOSE-003` and `WT-012` verified cancellation, live sessions and dirty files. Compared the red actions and permanent loss warning.
  Cases — `workspaces.force-delete`, `workspaces.delete-checkout`, `workspaces.close-batch`, `workspaces.close-group`, `agents.close`, `machines.server-restart`, `machines.ssh-inspection`.
- [x] **Dialogs · Background** (`dialog-backdrop`, macOS). Dim the original window while keeping text legible. Retain the thin modal outline and verify it on light and dark themes. Compared dark and light Add Machine, Settings and project close windows. The outline stays visible and background text stays sharp.
  Cases — `workspaces.close-group`, `agents.close`, `machines.add`, `settings.general`, `workspaces.palette`.
- [x] **Dialogs · Checkout paths** (`paths`, macOS). Shorten the actual home directory to ~ on the correct machine. Check that a similarly named directory is preserved. The native test distinguishes the home directory from a sibling with the same prefix. The batch capture preserves the remote path outside home.
  Cases — `workspaces.close-group`, `workspaces.close-batch`, `workspaces.delete-checkout`, `workspaces.force-delete`.
- [x] **Worktrees · Availability** (`worktree-availability`, Linux). Keep condition-based enablement. Check both the context menu on an eligible worktree and the palette on a repository where creation is unavailable. Use theme colors for these surfaces. The eligible worktree menu enabled New Worktree. The palette disabled it with no eligible repository. Read both control states in GTK.
  Cases — `menus.worktree`, `workspaces.palette`.
- [x] **New Worktree · Start from** (`worktree-start`, macOS). Place HEAD next to its label with the picker integrated into the field. Keep branch selection by mouse and keyboard and the modal outline. Opened the branch picker, selected main with the keyboard and restored HEAD with the mouse. `WT-005` covered invalid input.
  Cases — `workspaces.worktree-create`.
- [x] **Open Worktree · Checkout list** (`worktree-open`, macOS). Give paths room. Show icons and put Main beside the branch. Use the current theme for selection and the dialog border. Check already-open worktrees. Both open rows were insensitive. The remaining checkout was selected. `WT-009` opened a filtered checkout.
  Cases — `workspaces.worktree-open`.
- [x] **Move worktree · Destination** (`worktree-move`, macOS). Add a folder icon and a checkmark to the selected destination. Use a subtle themed highlight. Omit the darker list background when there is just one destination. The only destination showed a folder, a shortened path and a checkmark. Move was enabled. Cancel dismissed the dialog.
  Cases — `workspaces.worktree-move`.

## Settings and sessions

- [x] **Settings · Shortcut display** (`key-bindings`, macOS). Show every assigned shortcut, including Find Previous. Verify both shortcuts for a multi-binding action execute. `KEY-007` exercised two bindings and explicit unbinding. Native tests verify Ctrl+Alt+G for Find Previous and preserve Ctrl+Shift+G for Open Worktree.
  Cases — `settings.keyboard`, `workspaces.palette-filtered`.
- [x] **Agents · Integration manager** (`integrations`, macOS). Put install state next to the agent name and remove redundant path labels. Leave Done below the details. Verify missing and installed states. Compared Installed and missing states in one sheet. `AGENT-001` and `AGENT-006` exercised provider detection.
  Cases — `agents.integration-manager`.
- [x] **Agents · Stopped panes** (`agent-stop`, macOS). Fill the entire pane below the header with the stopped state. Remove the terminal-colored margin. Compared the shell and both agent states. The background reaches all pane edges below the header.
  Cases — `agents.stopped-shell`, `agents.stopped-managed`, `agents.stopped-manual`.
- [x] **Agents · Stopped shell** (`shell-stop`, macOS). Use a subdued pause icon and title. Give Start Shell more space and verify restart restores the terminal. Exited an installed shell, clicked Start Shell and ran a command in the replacement terminal in a disposable Wayland session.
  Cases — `agents.stopped-shell`.
- [x] **Agents · Progress feedback** (`agent-progress`, macOS). Add the hover glow and compact the step list. Verify hover and keyboard activation open the right details. Hovered the bar, focused Task progress from pane search and pressed Space. The step list opened. `PROGRESS-001` checked updated percentages.
  Cases — `agents.progress-hover`, `agents.progress-details`, `agents.progress`.

## Menus and machines

- [x] **Machine menu · Available actions** (`machine-menu`, macOS). Put Reconnect in the machine menu and keep Add Remote in its own entry point. Match action availability to the real machine state. Check connected, offline and busy machines. The native menu test checked connected, busy, offline and reconnecting states. The machine menu has no Add Remote action.
  Cases — `menus.machine`.
- [x] **Menus · Tint swatch** (`tint-menu`, macOS). Reserve the same swatch width for Default and colored tints. Use a plain checkmark without a surrounding circle. Verify the label and arrow stay still when switching. The native test compared label and swatch positions across every tint. Both menu captures show the check in the same column.
  Cases — `menus.tint-default`, `menus.tint-selected`, `menus.workspace`, `menus.worktree`, `menus.tab`, `menus.coordinator`.
- [x] **Menus · Disabled coordinator** (`coordinator-menu`, Linux). If Add Coordinator is disabled, omit its arrow and submenu. Check that an enabled row still opens the available providers. Verified the disabled menu item has no arrow. `COORD-007` and `COORD-008` launched each provider from the enabled submenu.
  Cases — `menus.workspace`, `menus.add-coordinator`.
- [x] **Machines · Connecting** (`machine-connecting`, macOS). Combine the machine name and Connecting on one line. Keep the spinner visible in both sidebar rows with long names. A separate capture with a long host name retained both sidebar spinners and the single-line connecting message.
  Cases — `machines.connecting`.
- [x] **Machines · Offline** (`machine-offline`, macOS). Show Offline and Reconnect in the main view. Keep the cause and retry schedule in the sidebar and verify reconnect. Compared the retry label and timeout detail. Clicking Reconnect replaced the offline view with Connecting.
  Cases — `machines.offline`.
- [x] **Machines · SSH destination** (`machine-edit`, macOS). Make only the name editable. Present SSH destination as a small label and a selectable monospaced value. The name was selected for editing. The SSH value is a selectable monospaced label.
  Cases — `machines.edit`.
- [x] **Local server · Details** (`server-details`, macOS). Group server status, version and terminal count with distinct labels. Omit protocol, dot and dash separators, and redundant prose on success. Preserve failure and safety information. The inspection capture shows separate status, version and terminal rows. Failure details and failure actions remain in the inspection path.
  Cases — `machines.server-inspect`.
- [x] **Local server · Update options** (`server-update`, macOS). Use one horizontal action row with deferred update left and the immediate action right. Confirm deferral does not stop sessions and show the impact of an immediate restart. Deferred the update, verified the pane IDs and cancelled it from the machine menu. The immediate action shows the terminal count.
  Cases — `machines.server-update`.
- [x] **Server takeover · Warning** (`server-takeover`, macOS). Keep the sidebar warning and a concise takeover dialog. Gate confirmation on server eligibility and preserve the warning about stopped terminals. Drop replay details. The eligible fixture showed the takeover warning and enabled confirmation. Cancel dismissed it. The connected fixture omitted the takeover action.
  Cases — `machines.server-takeover`.
- [x] **Remote server · Upgrade warning** (`remote-upgrade`, macOS). Show affected workspaces and terminal counts. Remove the introductory suggestion to connect to the current session. Preserve genuinely available connection choices. The inspection lists the workspace and running terminal counts with a restart warning. The actions follow the choices supplied by inspection.
  Cases — `machines.ssh-inspection`.
- [x] **SSH · Prompt placement** (`ssh-prompts`, macOS). Center both prompts, emphasize the heading and use selectable monospaced host and fingerprint text. Keep password entry secure and trust opt-in. Verified the centered captures. Enter took the default Cancel action for trust. The password prompt masked sample input and Escape dismissed it.
  Cases — `machines.ssh-trust`, `machines.ssh-password`.
- [x] **Warnings · Placement** (`warnings`, macOS). Use a narrower, raised warning with compact details on the themed surface. Check contrast and expand, copy and dismiss actions. Expanded the warning, clicked Copy, collapsed it and dismissed it. Compared the raised warning and recovery prompt.
  Cases — `feedback.warning`, `feedback.warning-details`, `upgrades.interrupted`.

## Updates and usage

- [x] **Upgrades · Badge** (`upgrade-badge`, macOS). Put the smaller update badge immediately left of Settings. Verify tab navigation still fits. The chip sits immediately left of Settings. The native tab test checked overflow and visibility at both ends.
  Cases — `upgrades.available`.
- [x] **Upgrades · Progress** (`upgrade-progress`, macOS). Place the status and download percentage below the relevant indicators. Test both staging and applying. Compared the percentage below the bar and the applying caption below the spinner. A native test checks the transfer and verification states.
  Cases — `upgrades.applying`, `upgrades.staging`.
- [x] **Upgrades · Offline warning** (`upgrade-offline`, macOS). Show the actual offline machine alongside session counts, without the extra future-confirmation sentence. Make the restart action legible on every theme. Keep sidebar and plan consistent. The native regression test verifies the plan fits without scrolling after download. Checked the offline row and restart control in all eight theme combinations.
  Cases — `upgrades.consent`, `upgrades.recover`.
- [x] **Upgrades · Retry** (`upgrade-retry`, macOS). Match the disabled Retry appearance when there is no eligible update to retry. Check the signed artifact mismatch with the same update state on both platforms. A blocked action must do nothing. Keep eligible retries available. Clicked the disabled Retry after the same signed release mismatch. The dialog stayed put. The native test checks both eligibility states.
  Cases — `upgrades.error`.
- [x] **Usage · Stale data** (`usage-stale`, macOS). Dim stale meters and add a clock. Remove the last-known and reconnect sentences from the details. Verify a successful refresh clears the stale indicator. The native refresh test verified clock visibility and meter opacity during an outage and after recovery with identical values.
  Cases — `usage.stale`.
- [x] **Appearance · Theme contrast** (`themes`, macOS). Use neutral meter tracks in Warm and muted secondary status text in light mode. Keep pane headers themed and pane names distinct from directories. Compared all four palettes in light and dark mode, including the Warm tracks, remote status and pane headers.
  Cases — `appearance.warm-dark`, `appearance.warm-light`, `appearance.midnight-dark`, `appearance.midnight-light`, `appearance.afterglow-dark`, `appearance.afterglow-light`, `appearance.night-owl-dark`, `appearance.night-owl-light`.

## Keep each platform as it is

- **Workspace · Sidebar space** (`sidebar`). On Linux, the workspace tree starts at the top. Build server fits beside Connected. On macOS, the tree starts below the sidebar toggle. Server and branch names cut off sooner.
- **Workspace · Tab overflow** (`tab-overflow`). On Linux, at narrow width two full tabs fit, followed by part of Terminal 2. On macOS, at narrow width four full tabs fit, followed by part of the next tab.
