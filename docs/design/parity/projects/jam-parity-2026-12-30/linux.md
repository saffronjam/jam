# Linux · desktop review of 30 December 2026

Project `jam-parity-2026-12-30` uses the saved answers to the [A/B review](../../index.html) at `0f5894859ff486f1819cb7fe95e787f8af0fd030`. The viewer follows the latest galleries. Use Git at that revision for the original screenshots.

Compare the [macOS reference](../../../macos/index.html) with the [Linux gallery](../../../linux/index.html). The platform next to each decision ID is the chosen reference. The instructions include the reviewer’s exceptions. Check each outcome on Linux and add test or screenshot evidence before closing it.

Start with the [Mac implementation notes](macos.md) for updated examples. Keep the existing Linux design for decisions won by Linux unless a task below refines it. Recheck availability against real server capabilities and matching data.

## UI Debug

- [ ] **UI Debug · Control panel** (`debug-panel`, Linux). Retain the dotted handle and clear exit action. Slim the controls and tab padding a little. At the smallest size, all five tabs must remain readable.
  Cases — `debug.worktrees`, `debug.panes`, `debug.window`, `debug.collapsed`.
- [ ] **UI Debug · Dialog names** (`debug-labels`, macOS). Use the destination dialog titles in the list, including Open Workspace and Workspace tint. Phrase confirmation entries as questions. Open each entry and match its title.
  Cases — `debug.dialogs-workspaces-end`, `debug.dialogs-workspaces`, `debug.dialogs-machines-end`, `debug.dialogs-machines`, `debug.dialogs-agents`, `debug.dialogs-tools`.
- [ ] **UI Debug · Upgrade selection** (`debug-upgrades`, macOS). Replace full-row selection color with a trailing checkmark. Change the state twice and verify there is exactly one check.
  Cases — `debug.upgrades`, `debug.upgrades-end`.

## File preview

- [ ] **File preview · Fit small images** (`preview-fit`, macOS). Keep a small image at its natural size in Fit. Large images must scale down, and 100% must still allow panning.
  Cases — `previews.image`, `previews.image-actual-size`.
- [ ] **File preview · Expanded view** (`preview-expanded`, macOS). Leave space around the expanded view. Dim the original pane without blurring the source or toolbar.
  Cases — `previews.expanded`, `previews.diff`.
- [ ] **File preview · Missing file** (`preview-missing`, macOS). Use a compact missing-file message with a shortened path and no warning triangle. Keep the full path accessible.
  Cases — `previews.error`.
- [ ] **File preview · Source spacing** (`preview-text`, macOS). Add a small inset above code and tighten line spacing. Check the same source at the same width for avoidable wrapping.
  Cases — `previews.text`, `previews.expanded`, `previews.raw`.
- [ ] **File preview · Find in table** (`preview-find`, macOS). Use a compact search panel and select the query on opening. Step through results and keep the matched row visible.
  Cases — `previews.find`.
- [ ] **File preview · PDF width** (`preview-pdf`, macOS). Compare the same PDF in Fit at the same viewport. Match the slightly larger Mac page scale and visible chart area without forcing a fixed percentage.
  Cases — `previews.pdf`.
- [ ] **File preview · Video controls** (`preview-video`, macOS). Use compact, legible controls below the picture with play, seeking and skip controls. Avoid text over the image. Test play, pause and seeking with a bright frame.
  Cases — `previews.video`.

## Workspace

- [ ] **Workspace · Rename** (`rename`, macOS). Keep the branch visible under the editor. Rename to “jam” and verify the full descender and selection are visible.
  Cases — `workspaces.rename-workspace`.
- [ ] **Workspace · Drag a tab** (`drag-tab`, macOS). Give the lifted tab a light outline. Preserve the existing Linux icon artwork and color.
  Cases — `workspaces.drag-tab`.
- [ ] **Workspace · Git badges** (`git-counts`, macOS). Increase contrast on additions, deletions and the review link. Check that long branch names truncate before colliding with them.
  Cases — `workspaces.git-review`.
- [ ] **Workspace · Find in pane** (`pane-find`, macOS). Keep a stable width for the counter and select the query on opening. Compare the empty, match and no-match states.
  Cases — `workspaces.find`, `workspaces.find-empty`, `workspaces.find-no-results`.
- [ ] **Command palette · Order** (`palette`, macOS). Put Find Next, Find Previous and workspace commands first. Check Open Worktree fits before scrolling and that filtering still works.
  Cases — `workspaces.palette`, `workspaces.palette-filtered`.
- [ ] **Workspace · Opening** (`opening`, macOS). Show a small “Creating Atlas…” caption under the spinner with the real workspace name.
  Cases — `workspaces.creating`.
- [ ] **Workspace · Opening failed** (`open-error`, macOS). Place a small warning beside the detail and give Retry and Dismiss equal emphasis. Try both routes.
  Cases — `workspaces.creation-error`.
- [ ] **Workspace · Remote folder picker** (`remote-folder`, macOS). Put the server name beside the title, use compact rows and place the caret at the end of the editable path. Typing should append.
  Cases — `workspaces.open-folder`.
- [ ] **Confirmations · Destructive actions** (`destructive`, Linux). Keep destructive actions red. Group affected workspaces and checkouts by machine, name and path. Show session and data loss accurately, including forced deletion. Check Cancel leaves everything intact.
  Cases — `workspaces.force-delete`, `workspaces.delete-checkout`, `workspaces.close-batch`, `workspaces.close-group`, `agents.close`, `machines.server-restart`, `machines.ssh-inspection`.
- [ ] **Dialogs · Background** (`dialog-backdrop`, macOS). Dim the original window while keeping text legible. Retain the thin modal outline and verify it on light and dark themes.
  Cases — `workspaces.close-group`, `agents.close`, `machines.add`, `settings.general`, `workspaces.palette`.
- [ ] **Dialogs · Checkout paths** (`paths`, macOS). Shorten the actual home directory to ~ on the correct machine. Check that a similarly named directory is preserved.
  Cases — `workspaces.close-group`, `workspaces.close-batch`, `workspaces.delete-checkout`, `workspaces.force-delete`.
- [ ] **Worktrees · Availability** (`worktree-availability`, Linux). Keep condition-based enablement. Check both the context menu on an eligible worktree and the palette on a repository where creation is unavailable. Use theme colors for these surfaces.
  Cases — `menus.worktree`, `workspaces.palette`.
- [ ] **New Worktree · Start from** (`worktree-start`, macOS). Place HEAD next to its label with the picker integrated into the field. Keep branch selection by mouse and keyboard and the modal outline.
  Cases — `workspaces.worktree-create`.
- [ ] **Open Worktree · Checkout list** (`worktree-open`, macOS). Give paths room. Show icons and put Main beside the branch. Use the current theme for selection and the dialog border. Check already-open worktrees.
  Cases — `workspaces.worktree-open`.
- [ ] **Move worktree · Destination** (`worktree-move`, macOS). Add a folder icon and a checkmark to the selected destination. Use a subtle themed highlight. Omit the darker list background when there is just one destination.
  Cases — `workspaces.worktree-move`.

## Settings and sessions

- [ ] **Settings · Shortcut display** (`key-bindings`, macOS). Show every assigned shortcut, including Find Previous. Verify both shortcuts for a multi-binding action execute.
  Cases — `settings.keyboard`, `workspaces.palette-filtered`.
- [ ] **Agents · Integration manager** (`integrations`, macOS). Put install state next to the agent name and remove redundant path labels. Leave Done below the details. Verify missing and installed states.
  Cases — `agents.integration-manager`.
- [ ] **Agents · Stopped panes** (`agent-stop`, macOS). Fill the entire pane below the header with the stopped state. Remove the terminal-colored margin.
  Cases — `agents.stopped-shell`, `agents.stopped-managed`, `agents.stopped-manual`.
- [ ] **Agents · Stopped shell** (`shell-stop`, macOS). Use a subdued pause icon and title. Give Start Shell more space and verify restart restores the terminal.
  Cases — `agents.stopped-shell`.
- [ ] **Agents · Progress feedback** (`agent-progress`, macOS). Add the hover glow and compact the step list. Verify hover and keyboard activation open the right details.
  Cases — `agents.progress-hover`, `agents.progress-details`, `agents.progress`.

## Menus and machines

- [ ] **Machine menu · Available actions** (`machine-menu`, macOS). Put Reconnect in the machine menu and keep Add Remote in its own entry point. Match action availability to the real machine state. Check connected, offline and busy machines.
  Cases — `menus.machine`.
- [ ] **Menus · Tint swatch** (`tint-menu`, macOS). Reserve the same swatch width for Default and colored tints. Use a plain checkmark without a surrounding circle. Verify the label and arrow stay still when switching.
  Cases — `menus.tint-default`, `menus.tint-selected`, `menus.workspace`, `menus.worktree`, `menus.tab`, `menus.coordinator`.
- [ ] **Menus · Disabled coordinator** (`coordinator-menu`, Linux). If Add Coordinator is disabled, omit its arrow and submenu. Check that an enabled row still opens the available providers.
  Cases — `menus.workspace`, `menus.add-coordinator`.
- [ ] **Machines · Connecting** (`machine-connecting`, macOS). Combine the machine name and Connecting on one line. Keep the spinner visible in both sidebar rows with long names.
  Cases — `machines.connecting`.
- [ ] **Machines · Offline** (`machine-offline`, macOS). Show Offline and Reconnect in the main view. Keep the cause and retry schedule in the sidebar and verify reconnect.
  Cases — `machines.offline`.
- [ ] **Machines · SSH destination** (`machine-edit`, macOS). Make only the name editable. Present SSH destination as a small label and a selectable monospaced value.
  Cases — `machines.edit`.
- [ ] **Local server · Details** (`server-details`, macOS). Group server status, version and terminal count with distinct labels. Omit protocol, dot and dash separators, and redundant prose on success. Preserve failure and safety information.
  Cases — `machines.server-inspect`.
- [ ] **Local server · Update options** (`server-update`, macOS). Use one horizontal action row with deferred update left and the immediate action right. Confirm deferral does not stop sessions and show the impact of an immediate restart.
  Cases — `machines.server-update`.
- [ ] **Server takeover · Warning** (`server-takeover`, macOS). Keep the sidebar warning and a concise takeover dialog. Gate confirmation on server eligibility and preserve the warning about stopped terminals. Drop replay details.
  Cases — `machines.server-takeover`.
- [ ] **Remote server · Upgrade warning** (`remote-upgrade`, macOS). Show affected workspaces and terminal counts. Remove the introductory suggestion to connect to the current session. Preserve genuinely available connection choices.
  Cases — `machines.ssh-inspection`.
- [ ] **SSH · Prompt placement** (`ssh-prompts`, macOS). Center both prompts, emphasize the heading and use selectable monospaced host and fingerprint text. Keep password entry secure and trust opt-in.
  Cases — `machines.ssh-trust`, `machines.ssh-password`.
- [ ] **Warnings · Placement** (`warnings`, macOS). Use a narrower, raised warning with compact details on the themed surface. Check contrast and expand, copy and dismiss actions.
  Cases — `feedback.warning`, `feedback.warning-details`, `upgrades.interrupted`.

## Updates and usage

- [ ] **Upgrades · Badge** (`upgrade-badge`, macOS). Put the smaller update badge immediately left of Settings. Verify tab navigation still fits.
  Cases — `upgrades.available`.
- [ ] **Upgrades · Progress** (`upgrade-progress`, macOS). Place the status and download percentage below the relevant indicators. Test both staging and applying.
  Cases — `upgrades.applying`, `upgrades.staging`.
- [ ] **Upgrades · Offline warning** (`upgrade-offline`, macOS). Show the actual offline machine alongside session counts, without the extra future-confirmation sentence. Make the restart action legible on every theme. Keep sidebar and plan consistent.
  Cases — `upgrades.consent`, `upgrades.recover`.
- [ ] **Upgrades · Retry** (`upgrade-retry`, macOS). Match the disabled Retry appearance when there is no eligible update to retry. Check the signed artifact mismatch with the same update state on both platforms. A blocked action must do nothing. Keep eligible retries available.
  Cases — `upgrades.error`.
- [ ] **Usage · Stale data** (`usage-stale`, macOS). Dim stale meters and add a clock. Remove the last-known and reconnect sentences from the details. Verify a successful refresh clears the stale indicator.
  Cases — `usage.stale`.
- [ ] **Appearance · Theme contrast** (`themes`, macOS). Use neutral meter tracks in Warm and muted secondary status text in light mode. Keep pane headers themed and pane names distinct from directories.
  Cases — `appearance.warm-dark`, `appearance.warm-light`, `appearance.midnight-dark`, `appearance.midnight-light`, `appearance.afterglow-dark`, `appearance.afterglow-light`, `appearance.night-owl-dark`, `appearance.night-owl-light`.

## Keep each platform as it is

- **Workspace · Sidebar space** (`sidebar`). On Linux, the workspace tree starts at the top. Build server fits beside Connected. On macOS, the tree starts below the sidebar toggle. Server and branch names cut off sooner.
- **Workspace · Tab overflow** (`tab-overflow`). On Linux, at narrow width two full tabs fit, followed by part of Terminal 2. On macOS, at narrow width four full tabs fit, followed by part of the next tab.
