# Linux desktop handoff for workspace and tab improvements

The Rust daemon, CLI and bundled Jam skill implement the behavior below for both platforms. This handoff describes how the macOS client presents it and what the Linux desktop can reuse.

## Move a running worktree

Show **Move to Workspace…** on a workspace when its owning endpoint advertises `worktree_regroup` and the workspace has `linked_checkout: true`. The daemon derives this flag from the workspace's saved path. A shell changing directory has no effect on eligibility. Missing flags default to false.

The picker lists top-level workspaces on the same machine, including workspaces for other repositories. Exclude the source, its current parent and workspaces being closed. Show each destination's name and path. Before enabling Move, show the source and all its current children and require a destination selection.

![Worktree destination picker with fixture workspaces](workspace-improvements/worktree-destination.png)

Send the source, original parent, proposed parent and ordered list of current child IDs in one request. For example, the following moves a top-level worktree and its child under another workspace. The IDs are illustrative.

```json
{"RegroupWorktree":{"workspace":"checkout-A","from":null,"parent":"project-B","children":["checkout-C"]}}
```

- Apply the returned `State`. The source and its former children become siblings at the end of the destination group. Their order, workspace IDs, paths, Git identities, tabs and live PTYs survive the move. When a group spans repositories, use the existing repository headings.
- On a grouped linked checkout, offer **Convert to Workspace**. Send its current parent in `from` and `null` in `parent`. The promoted workspace goes at the bottom of its machine.
- A stale parent, changed child list, invalid destination or checkout that no longer qualifies produces an error. Reopen the picker against current state. The proxy qualifies workspace references, including the `children` array. Use the same endpoint for every ID.
- Closing the destination group stops the terminals of its current members. List those members in the confirmation. The checkout directories and branches stay on disk. Existing agents keep their coordination root and assignments when moved. Desktop grouping reads `parent`. The optional `team_root` is used by the daemon for coordination.
- Opening an already-open checkout returns its workspace ID. If old sessions share that path, the requested group wins. To deliberately change ownership, use Move.

See the [protocol](../../crates/jam-core/src/protocol.rs), [group mutation](../../crates/jam-core/src/workspaces.rs), [picker](../../apps/macos/Sources/Jam/WorktreeDestinationPicker.swift) and [ownership decision](../adr/0007-workspace-owned-checkouts.md).

## Rename and tint an existing tab

Read the tab ID from `jam workspace list --json`. Pass the same global `--remote <machine>` to each command when targeting an SSH endpoint.

```sh
jam tab rename --tab "$tab" --name "Review results"
jam tab tint --tab "$tab" --color teal
jam tab tint --tab "$tab" --color '#375B83'
jam tab tint --tab "$tab" --color default
```

Endpoints advertising `tab_appearance` accept `RenameTab {tab, name}` and `TintTab {tab, color}`. The resulting tab carries an optional uppercase `#RRGGBB` in `tint`. Clearing the tint removes the field. Read older state with a missing tint as the theme default. The CLI reports a server upgrade requirement for these commands on older endpoints.

The presets are red, orange, yellow, green, teal, blue, purple and pink. The server resolves the preset to a color. Render that color from state so other clients see changes and the tab retains its appearance after restart. An inactive tab mixes 15% tint into the theme background and uses the tint for its outline. A selected tab uses the chosen hue and darkens bright tints for contrast with its white label. The drag preview uses the same fill. See [tab rendering](../../apps/macos/Sources/Jam/Jam.swift) and [drag handling](../../apps/macos/Sources/Jam/TabDragging.swift).

## Sidebar and toolbar

- Start the sidebar at 236 points. The native divider owns the entire resize gesture and saves the chosen width locally. Keep a minimum of 196 points and reserve at least 360 for the detail view. Narrowing a window temporarily clamps the displayed width. Widening it restores the saved preference.
- The sidebar scroller overlays the list, including when the system requests an always-visible scrollbar. Reserve a separate scrollbar lane even while it is hidden so the thumb and the 28-point disclosure targets can both receive clicks.
- Keep tabs and Add on the left. Pin Settings to the far right of the window, with **Upgrade available** immediately to its left when present. Reserve the actual action-group width before sizing the scrollable tabs.
- Carry the active theme across the whole title bar, including above an open file drawer. Paint the shared terminal and drawer background through the top safe area. The native window can reapply its system backing after launch.
- Ctrl+Shift+T on a remote workspace selects one new tab on that endpoint. When the daemon replies, the new terminal takes keyboard focus. The original tab keeps its live pane. Resizing the window keeps the selected tab reachable.

![Upgrade and Settings at the right edge above the preview drawer](workspace-improvements/toolbar-drawer.png)

## Appearance

Night Owl and Afterglow are desktop appearance preferences. Use the same theme with System, Light or Dark, preview it across the window while Settings is open, and persist the choice on Save. Night Owl uses charcoal and silver in dark mode and neutral paper and graphite in light mode. Afterglow uses aubergine and periwinkle in dark mode and pale lavender and indigo in light mode. The full sRGB values for terminal, sidebar, panels, selection, text, accent and borders are in [apps/macos/Sources/Jam/TerminalAppearance.swift](../../apps/macos/Sources/Jam/TerminalAppearance.swift). Apply the terminal colors to default cells and preserve explicit ANSI colors.

## Claude and Codex usage

Both providers use the same popover. Inherit the active Jam theme and window color scheme. Use the theme surface and dividers, themed buttons and usage-meter track, and the same usage colors as the sidebar. Preserve provider-specific fields and actions, including reset credits when available for the selected account. See [UsagePanel](../../apps/macos/Sources/Jam/UsagePanel.swift) and [UsageDetails](../../apps/macos/Sources/Jam/UsageDetails.swift).

| Claude | Codex |
| --- | --- |
| ![Claude usage detail](workspace-improvements/usage-claude.png) | ![Codex usage detail](workspace-improvements/usage-codex.png) |

## Agent guidance and local regression checks

The [bundled Jam skill](../../skills/jam/SKILL.md) and coordinator instructions use Jam's own CLI. Match the repository path and workspace ID on the requested machine, pass that workspace to worktree create or open, and verify each resulting parent and worker pane. An agent's coordinator ID and the checkout's sidebar parent are distinct. These steps also work on machines with no external Git skill.

The [daemon integration tests](../../crates/jam/tests/persistence.rs) exercise moves across repositories, promotion, stale picker rejection, shell PID continuity, rollback on rejected requests, close behavior and restart persistence. The [native fixtures](../../apps/macos/Tests/JamUITests/TerminalSwitchTests.swift) cover overlay width, compact toolbar layout, keyboard focus, both usage popovers and the destination picker. The [sidebar interaction fixture](../../apps/macos/Tests/JamUITests/SidebarInteractionTests.swift) exercises the actual window hit targets and divider tracking and samples the WindowServer image above the open drawer. The screenshots come from native fixtures. The header checks also cover the minimum 800-point window, the visible upgrade control and the native window background in all four themes.

## Hosted previews in pane headers

Read `Pane.links` on local and remote snapshots. Show a compact, themed link button for each visible preview alongside pane progress. When the header gets narrow, collect remaining chips under a count button. Clicking a chip opens the browser. The Jam context menu offers **Copy URL**, **Rename…**, and **Remove Chip**. The rename sheet changes only the display name. Removal hides the chip and releases the desktop's forwarding reference. The agent still owns the hosted service.

| Pane header | Narrow split |
| --- | --- |
| ![Pane header with Dashboard and API docs chips](workspace-improvements/hosted-links.png) | ![Narrow pane header with chip overflow](workspace-improvements/hosted-links-compact.png) |

Show **Close Preview** for links with a shutdown method. Keep the label and chip visible while awaiting shutdown. Agent-managed previews accept another click at any time. Process-managed previews disable the action until shutdown succeeds or fails. Show any error in the tooltip. Both open and copy call the native `preview_url` action with `id` (the endpoint), `pane` and `link`. It returns a ready-to-use `url`. This preserves paths, query strings and fragments and supports authenticated SSH connections. The normal native state request retires unused forwards. A client calling Rust directly should pass raw remote snapshots to `remote::previews::retain`.

See the [protocol contract](../protocol.md), [agent commands and cleanup rules](../../skills/jam/SKILL.md), and [Swift chip and context menu](../../apps/macos/Sources/Jam/PaneLinks.swift).

Workspace and worktree sidebar tints now travel with the workspace snapshot. Prefer its `tint` value to a previously saved desktop color, including an explicit `default` reset. Gate the shared picker on `workspace_appearance`. A selected tab with a custom tint keeps its hue. Tab context menus expose the same preset, custom and reset choices as the sidebar. Opening and closing tabs leave earlier tabs stationary. Closing a tab or hosted link fades it in place, then moves the items to its right together. The tab viewport and New Tab button follow the same motion. Launching or exiting a provider crossfades the header icon, title and activity indicator together. Both transitions respect Reduce Motion.

Claude result and direct-message handoffs follow the same sender-authenticated path as assignments. The worker receives a `handoff` with its result. Tasks support coordinator acceptance or a required independent review through `task_review_policy`.
