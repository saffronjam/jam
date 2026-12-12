"""Reviewed product expectations, never populated from application implementation."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Case:
    id: str
    title: str
    steps: tuple
    fixture: str | None = None
    behavior_ids: tuple[str, ...] = ()


CASES = []


def case(id, title, *steps, fixture=None, behavior_ids=()):
    CASES.append(Case(id, title, steps, fixture, tuple(behavior_ids)))


case(
    "TERM-001",
    "A shell command runs in the opened workspace",
    ("shell_cwd", "launch-directory.txt"),
)
case(
    "TERM-003",
    "Colored Unicode output survives terminal capture",
    # Emit exact UTF-8 bytes through ASCII shell input. Physical text entry has
    # separate INPUT cases, including ordinary clipboard paste below.
    ("run", "printf '\\033[31m" + "".join(f"\\{byte:03o}" for byte in "日本語 café é 🚀".encode()) + "\\033[0m\\n'"),
    ("output", "日本語 café é 🚀"),
)
case("TERM-005", "Large output reaches its final line", ("run", "seq 1 10000"), ("output", "10000"))
case(
    "TERM-009",
    "Accessible terminal text updates after a shell command",
    ("run", "printf '\\naccessible-output\\n'"),
    ("visible", "accessible-output"),
)
case(
    "TERM-006",
    "Terminal geometry reaches the PTY",
    ("run", "stty size"),
    ("output_regex", r"\b[1-9]\d* [1-9]\d*\b"),
)
case(
    "TERM-007",
    "Control-C interrupts a running program",
    ("interrupt_probe",),
    ("chord", "ctrl+c"),
    ("interrupted",),
    ("run", "printf 'after-interrupt'"),
    ("output", "after-interrupt"),
)
case(
    "TERM-008",
    "Alternate screen exits without losing history",
    ("run", "printf 'before-alt\\n\\033[?1049halternate\\033[?1049lafter-alt'"),
    ("output", "after-alt"),
    ("output", "before-alt"),
)

layout_sample = "[azerty] {123}: y-z @|"
for index, layout in enumerate(("French", "German"), 1):
    case(
        f"LAYOUT-{index:03}",
        f"Native {layout} input preserves text, punctuation and shortcuts",
        ("probe", "sequence", "90"),
        ("input_source", layout),
        ("click", "Terminal", "terminal", 0),
        ("type", layout_sample),
        ("finish_probe",),
        ("probe_hex", layout_sample.encode("ascii").hex()),
        ("chord", "ctrl+shift+t"),
        ("count", "tabs", 2),
        ("run", "printf layout-after-shortcut"),
        ("output", "layout-after-shortcut"),
        ("restore_input_source",),
    )

case(
    "SCALE-001",
    "Native high-density output preserves pixels, hit testing and PTY geometry",
    ("resize", 1000, 660),
    ("remember_layout",),
    ("remember_pids",),
    ("run", "printf '\\116\\101\\124\\111\\126\\105 SCALE 7429'"),
    ("visual_text", "NATIVE SCALE 7429"),
    ("display_scale", "high"),
    ("native_scale", "high"),
    ("visual_text", "NATIVE SCALE 7429"),
    ("geometry_probe",),
    ("resize", 900, 580),
    ("geometry_changed",),
    ("run", "printf '\\123\\103\\101\\114\\105\\104 INPUT 1954'"),
    ("visual_text", "SCALED INPUT 1954"),
    ("same_pids",),
    ("same_layout",),
    ("display_scale", "normal"),
    ("native_scale", "normal"),
    ("run", "printf '\\122\\105\\123\\124\\117\\122\\105\\104 SCALE 8263'"),
    ("visual_text", "RESTORED SCALE 8263"),
)

case(
    "MOTION-001",
    "Native reduced motion preserves navigation, modal focus and terminal input",
    ("native_reduced_motion",),
    ("count", "workspaces", 1),
    ("remember_layout",),
    ("remember_pids",),
    ("chord", "ctrl+shift+p"),
    ("target_visible", "Search commands, workspaces, tabs, and panes", "field"),
    ("key", "ESCAPE"),
    ("settings", "Appearance"),
    ("click", "Cancel", "button"),
    ("run", "printf '\\115\\117\\124\\111\\117\\116 READY 4638'"),
    ("visual_text", "MOTION READY 4638"),
    ("same_layout",),
    ("same_pids",),
    fixture="native-reduced-motion",
)

for case_id, text in (
    ("CLIP-001", "ordinary single-line paste"),
    ("CLIP-004", "日本語 café  and\ttabs\nsecond line é 🚀 👨‍👩‍👧‍👦"),
):
    case(
        case_id,
        f"Clipboard paste preserves {text!r}",
        ("clipboard", text),
        ("begin_input", "cat > pasted.txt"),
        ("paste",),
        ("key", "ENTER"),
        ("chord", "ctrl+d"),
        ("chord", "ctrl+d"),
        ("file_text", "pasted.txt", text + "\n"),
    )

for i, (title, kind, count) in enumerate(
    (
        ("New Tab", "tabs", 2),
        ("Split Right", "panes", 2),
        ("Split Down", "panes", 2),
        ("New Workspace", "workspaces", 2),
    ),
    1,
):
    case(
        f"NAV-{i:03}",
        title + " creates exactly one object",
        ("command", title),
        ("key", "ESCAPE"),
        ("count", kind, count),
    )
case(
    "TAB-001",
    "Closing a tab terminates its pane",
    ("command", "New Tab"),
    ("key", "ESCAPE"),
    ("context", "Tab 2", "button"),
    ("click", "Close Tab", "menu"),
    ("count", "tabs", 1),
    ("count", "panes", 1),
)
case(
    "TAB-002",
    "Middle click closes a background tab",
    ("command", "New Tab"),
    ("key", "ESCAPE"),
    ("middle", "Tab 1"),
    ("count", "tabs", 1),
)
case(
    "TAB-003",
    "Renamed tab persists after reopening",
    ("clipboard", "Review 日本語"),
    ("context", "Tab 1"),
    ("click", "Rename"),
    ("fill", "Tab name", "Review 日本語"),
    ("field_value", "Tab name", "Review 日本語"),
    ("key", "ENTER"),
    ("tab_name", "Review 日本語"),
    ("relaunch",),
    ("visible", "Review 日本語"),
)
case(
    "TAB-004",
    "Escape cancels inline rename",
    ("context", "Tab 1"),
    ("click", "Rename"),
    ("type", "must-not-save"),
    ("key", "ESCAPE"),
    ("visible", "Tab 1"),
    ("absent", "must-not-save"),
)
case(
    "LIFE-001",
    "Closing and reopening the app retains the shell process",
    ("remember_pids",),
    ("relaunch",),
    ("same_pids",),
)
case(
    "LIFE-002",
    "Settings keeps typed keys out of the terminal and returns focus on Cancel",
    ("probe", "raw", "60"),
    ("settings", "Appearance"),
    ("type", "do-not-send-to-shell"),
    ("probe_no_input",),
    ("click", "Cancel"),
    ("probe_key", "x"),
    ("probe_hex", "78"),
)
case(
    "LIFE-003",
    "Daemon restart does not replay a command",
    ("run", "printf x >> executions"),
    ("restart_server",),
    ("file_text", "executions", "x", 2),
)
case(
    "LIFE-004",
    "Cancelled server restart leaves the shell alive",
    ("remember_pids",),
    ("context", "Local", "machine"),
    ("click", "Restart Server…"),
    ("click", "Cancel"),
    ("same_pids",),
)

TOGGLES = (
    ("General", "Close workspace after its last tab closes", "close_empty_workspaces", False),
    ("General", "Close tab after its last pane closes", "close_empty_tabs", True),
    ("General", "Allow deleting checkout files", "allow_workspace_deletion", True),
    ("General", "Copy text on selection", "copy_on_select", True),
    ("General", "Automatically check for updates", "automatic_check_updates", True),
    ("Coordination", "Automatically resume interrupted work", "resume_interrupted_work", True),
)
for case_id, section in (("CFG-001", "General"), ("CFG-016", "Coordination")):
    controls = [(label, key) for group, label, key, _ in TOGGLES if group == section]
    original = {key: default for _, _, key, default in TOGGLES}
    expected = original.copy()
    steps = []
    for label, key in controls:
        # A miswired switch must fail even when two switches share a default.
        steps += [("settings", section), ("click", label, "toggle"), ("save",)]
        expected[key] = not original[key]
        steps += [("config", field, value) for field, value in expected.items()]
    steps += [("relaunch",), ("settings", section)]
    restore = [("click", label, "toggle") for label, _ in controls]
    steps += [*restore, ("click", "Cancel", "button")]
    steps += [("config", key, value) for key, value in expected.items()]
    steps += [("settings", section), *restore, ("save",)]
    steps += [("config", key, value) for key, value in original.items()]
    case(case_id, f"{section} switches save independently and cancelled reversions are discarded", *steps)

appearance_steps = []
for appearance in ("Light", "System", "Dark"):
    appearance_steps += [
        ("settings", "Appearance"), ("click", appearance), ("save",),
        ("config", "appearance", appearance.lower()),
    ]
case(
    "CFG-019",
    "Switching between all three appearances persists the selected mode",
    *appearance_steps,
    ("relaunch",), ("settings", "Appearance"), ("save",), ("config", "appearance", "dark"),
)
case(
    "CFG-022",
    "External edits invalidate an open draft and survive reopening settings",
    ("settings", "General"),
    ("write_config", 'max_agents_per_coordinator = 3\nappearance = "dark"\n'),
    ("visible", "Settings changed outside this window"),
    ("disabled", "Save"),
    ("click", "Cancel"),
    ("config", "max_agents_per_coordinator", 3),
    ("settings", "Appearance"),
    ("save",),
    ("config", "appearance", "dark"),
    ("config", "max_agents_per_coordinator", 3),
)
case(
    "CFG-024",
    "An invalid settings file reports the error and the terminal remains usable",
    ("write_config", 'appearance = "invalid"\n'),
    ("visible", "Could not load settings"),
    ("run", "printf still-running"),
    ("output", "still-running"),
)
case(
    "CFG-032",
    "Saving through a symlink preserves it",
    ("config_symlink",),
    ("settings", "Appearance"),
    ("click", "Dark"),
    ("save",),
    ("config", "appearance", "dark"),
    ("symlink_preserved",),
)

case(
    "KEY-001",
    "Default keyboard shortcuts create a tab, both splits and a workspace",
    ("chord", "ctrl+shift+t"), ("key", "ESCAPE"), ("count", "tabs", 2),
    ("chord", "ctrl+shift+e"), ("key", "ESCAPE"), ("tab_split_directions", "Tab 2", ["right"]),
    ("enabled", "Split down", "button", {"index": 1}),
    ("chord", "ctrl+shift+o"), ("key", "ESCAPE"), ("tab_split_directions", "Tab 2", ["right", "down"]),
    ("count", "panes", 4),
    ("chord", "ctrl+shift+n"), ("key", "ESCAPE"), ("count", "workspaces", 2),
)
case(
    "KEY-007",
    "Both custom chords open tabs and explicit unbinding survives restart",
    ("write_config", '[bindings]\nnew_tab = ["ctrl+alt+j", "ctrl+alt+k"]\n'),
    ("relaunch",),
    ("chord", "ctrl+alt+j"),
    ("target_visible", "Tab 2", "button"),
    ("count", "tabs", 2),
    ("chord", "ctrl+alt+k"),
    ("target_visible", "Tab 3", "button"),
    ("count", "tabs", 3),
    ("write_config", "[bindings]\nnew_tab = []\n"),
    ("relaunch",),
    ("chord", "ctrl+alt+j"),
    ("chord", "ctrl+alt+k"),
    ("chord", "ctrl+shift+t"),
    ("settle_count", "tabs", 3),
)

case(
    "FIND-001",
    "History search updates its count for a new query and returns focus on Escape",
    ("run", "printf 'first needle\\nsecond needle 日本語\\n'"),
    ("command", "Find in Tab History"),
    ("fill", "Find in tab history", "needle"),
    ("visible", "1/2"),
    ("fill", "Find in tab history", "日本語"),
    ("visible", "1/1"),
    ("fill", "Find in tab history", "never-produced-59104"),
    ("stable_visible", "0/0", 1),
    ("key", "ESCAPE"),
    ("absent", "Find in tab history"),
    ("run_focused", "printf after-find"),
    ("output", "after-find"),
)
case(
    "FIND-007",
    "Find follows a query across a soft-wrapped terminal line",
    (
        "run",
        "cols=$(stty size); cols=${cols##* }; printf '%*s%s\\n' \"$((cols-4))\" '' 'boundary-search'",
    ),
    ("command", "Find in Tab History"),
    ("fill", "Find in tab history", "boundary-search"),
    ("visible", "1/1"),
)

case(
    "RACE-001",
    "Rapid history queries settle on the final query without later stale counts",
    ("run", "seq 1 6000 | sed 's/^/racealpha-/'; printf '\\nfinal-racebeta\\n'"),
    ("remember_layout",),
    ("remember_pids",),
    ("command", "Find in Tab History"),
    ("query_burst", "Find in tab history", ("racealpha", "no-match-1973", "racealpha", "final-racebeta")),
    ("field_value", "Find in tab history", "final-racebeta"),
    ("stable_visible", "1/1", 2),
    ("key", "ESCAPE"),
    ("absent", "Find in tab history"),
    ("run_focused", "printf search-final-query-focus"),
    ("output", "search-final-query-focus"),
    ("same_layout",),
    ("same_pids",),
)
case(
    "RACE-002",
    "Dismissing rapidly replaced history queries keeps search closed and restores terminal focus",
    ("run", "seq 1 6000 | sed 's/^/cancel-races-/'"),
    ("remember_layout",),
    ("remember_pids",),
    ("command", "Find in Tab History"),
    ("query_burst", "Find in tab history", ("cancel-races", "never-matches-8249", "cancel-races")),
    ("key", "ESCAPE"),
    ("absent", "Find in tab history"),
    ("run_focused", "printf cancelled-search-focus"),
    ("output", "cancelled-search-focus"),
    ("absent", "Find in tab history"),
    ("same_layout",),
    ("same_pids",),
)
case(
    "RACE-003",
    "History results follow the selected tab after rapid query replacement",
    ("run", "printf scope-first-tab"),
    ("command", "New Tab"),
    ("absent", "Search commands, workspaces, tabs, and panes"),
    ("count", "tabs", 2),
    ("run", "printf scope-second-tab"),
    ("remember_layout",),
    ("remember_pids",),
    ("command", "Find in Tab History"),
    ("query_burst", "Find in tab history", ("scope-first-tab", "no-match-5917", "scope-second-tab")),
    ("click", "Tab 1", "button"),
    ("field_value", "Find in tab history", "scope-second-tab"),
    ("stable_visible", "0/0", 2),
    ("click", "Tab 2", "button"),
    ("stable_visible", "1/1", 2),
    ("key", "ESCAPE"),
    ("absent", "Find in tab history"),
    ("run_focused", "printf search-scope-focus"),
    ("output", "search-scope-focus"),
    ("same_layout",),
    ("same_pids",),
)

case(
    "WT-001",
    "A worktree with a Unicode branch name starts at the selected revision",
    ("git_tag_before_head", "fixture-base"),
    ("command", "New Worktree"),
    ("fill", "Branch name", "feature/日本語-with-dashes"),
    ("fill", "Base revision", "fixture-base"),
    ("click", "Create"),
    ("count", "workspaces", 2),
    ("git_branch", "feature/日本語-with-dashes", "fixture-base"),
)
case(
    "WT-004",
    "Cancelling worktree creation preserves the repository",
    ("command", "New Worktree"),
    ("fill", "Branch name", "cancelled"),
    ("click", "Cancel"),
    ("settle_count", "workspaces", 1),
    ("git_no_branch", "cancelled"),
)
case(
    "WT-005",
    "Invalid base revision produces a recoverable error",
    ("remember_layout",),
    ("remember_pids",),
    ("command", "New Worktree"),
    ("fill", "Branch name", "bad-base"),
    ("fill", "Base revision", "no-such-ref"),
    ("click", "Create"),
    ("visible", "invalid reference: no-such-ref"),
    ("enabled", "Retry", "button"),
    ("count", "workspaces", 1),
    ("same_layout",),
    ("same_pids",),
    ("git_no_branch", "bad-base"),
)

# These cases require external controlled services/artifacts. Their recipe creates
# only fixtures; each UI action and assertion remains in this independent suite.
case("AGENT-001", "Integrations identifies missing providers",
     ("command", "Agent Integrations"), ("visible", "Not detected"), fixture="provider-missing")
case("AGENT-005", "Integrations offers to update an outdated skill",
     ("command", "Agent Integrations"), ("visible", "Update"), fixture="provider-outdated")

for i, (recipe, expected) in enumerate((
    ("queued-task", "Queued for delivery"),
    ("waiting-agent", "Waiting for agent readiness"),
    ("accepted-task", "awaiting acknowledgement"),
    ("acknowledged-task", "Acknowledged by agent"),
    ("failed-task", "Delivery failed"),
    ("completed-task", "fixture-result"),
), 1):
    case(f"COORD-{i:03}", recipe.replace("-", " "),
         ("command", "Settings"), ("click", "Tasks and Agents"), ("visible", expected),
         fixture=recipe)

case(
    "REMOTE-015", "Inspecting a new SSH machine leaves it untouched until Install & Connect",
    ("click", "Add Machine", "button"), ("fill", "Name", "New machine"),
    ("fill", "SSH destination, e.g. dev@dev-server", "jam-fixture"),
    ("click", "Continue", "button"), ("visible", "Not installed", 60),
    ("enabled", "Install & Connect", "button"), ("remote_installation", "absent"),
    ("click", "Cancel", "button"), ("remote_installation", "absent"),
    ("click", "Add Machine", "button"), ("fill", "Name", "New machine"),
    ("fill", "SSH destination, e.g. dev@dev-server", "jam-fixture"),
    ("click", "Continue", "button"), ("visible", "Not installed", 60),
    ("click", "Install & Connect", "button"), ("remote_installation", "running"),
    ("visible", "Connected", 60),
    ("click", "New machine", "machine"),
    ("visible", "Server Details"), ("visible", "Running", 60),
    ("click", "Cancel", "button"),
    ("remember_layout",),
    ("context", "New machine", "row"),
    ("no_control", "Disconnect", "menu"),
    ("enabled", "New Workspace", "menu"),
    ("click", "New Workspace", "menu"),
    ("created_workspace", "/home/fixture", True),
    ("visible", "fixture@jam-fixture:~$", 90),
    ("type_shell_command", "mkdir -p project && printf '%s' \"$PWD\" > project/from-heading"),
    ("key", "ENTER"),
    ("remote_file_text", "from-heading", "/home/fixture"),
    ("same_layout",),
    ("context", "Local", "row"),
    ("no_control", "Add Remote…", "menu"),
    ("click", "New Workspace", "menu"),
    ("created_workspace", ".", False),
    fixture="remote-blank", behavior_ids=("diagnostics",),
)
case(
    "REMOTE-002", "A machine offline at launch offers a reconnect and disables restart",
    ("visible", "Server unavailable", 60),
    ("context", "Fixture", "machine"),
    ("enabled", "Reconnect", "menu"), ("disabled", "Restart Server…", "menu"),
    ("enabled", "Remove Remote", "menu"), ("click", "Remove Remote", "menu"),
    ("machine_absent", "Fixture"),
    fixture="remote-offline", behavior_ids=("diagnostics",),
)
case(
    "REMOTE-003", "A rejected public key leaves the remote offline without prompting",
    ("visible", "Server unavailable"), ("absent", "SSH Authentication"),
    ("remote_rejected", "Permission denied"),
    ("context", "Fixture", "machine"), ("enabled", "Reconnect", "menu"),
    ("key", "ESCAPE"), ("remote_workspace_preserved",),
    fixture="remote-auth-rejected", behavior_ids=("diagnostics",),
)
case(
    "REMOTE-005", "An incompatible server requires explicit takeover",
    ("visible", "Takeover required", 60), ("context", "Fixture", "machine"),
    ("enabled", "Take Over Server…", "menu"), ("disabled", "Restart Server…", "menu"),
    ("key", "ESCAPE"), ("remote_workspace_preserved",),
    fixture="remote-incompatible",
)
case(
    "REMOTE-006", "Disconnecting the client leaves the original remote shell running",
    ("remote_shell",), ("remote_workspace_preserved",),
    ("context", "Fixture", "machine"), ("click", "Disconnect", "menu"),
    ("context", "Fixture", "machine"),
    ("disabled", "Disconnect"), ("enabled", "Reconnect", "menu"),
    ("key", "ESCAPE"), ("remote_workspace_preserved",),
    fixture="remote-connected",
)
case(
    "REMOTE-008", "Cancelling a rename keeps the remote removable without stopping its shell",
    ("remote_shell",), ("context", "Fixture", "machine"), ("click", "Edit Remote…", "menu"),
    ("fill", "Name", "Discarded remote name"),
    ("enabled", "Save", "button"), ("click", "Cancel", "button"),
    ("context", "Fixture", "machine"), ("click", "Remove Remote", "menu"),
    ("machine_absent", "Fixture"), ("remote_workspace_preserved",),
    fixture="remote-connected",
)

for id, recipe, confirmation, error in (
    ("REMOTE-011", "remote-password-required", "Continue", "Permission denied"),
    ("REMOTE-013", "remote-host-untrusted", "Trust Host", "Host key verification failed"),
):
    reconnect = [
        ("context", "Fixture", "machine"),
        ("click", "Reconnect", "menu"),
        ("dialog", "SSH Authentication"),
    ]
    if confirmation == "Continue":
        # Inspecting the server, discovering its socket and setting up the
        # forwarding connection each use a separately authenticated SSH login.
        answer = [("type", "fixture-local-only"), ("dialog_button", "Continue")]
        accept = [*answer, ("dialog", "SSH Authentication"), *answer,
                  ("dialog", "SSH Authentication"), *answer]
    else:
        accept = [("dialog_button", "Trust Host")]
    case(
        id,
        "Cancelled SSH " + ("password entry" if confirmation == "Continue" else "host trust")
        + " can be retried against the original running shell",
        ("visible", "Server unavailable", 90), *reconnect,
        ("dialog_button", "Cancel"), ("finish_dialogs",), ("absent", "SSH Authentication"),
        ("visible", "Server unavailable", 60), ("remote_rejected", error),
        ("remote_workspace_preserved",),
        *reconnect, *accept, ("finish_dialogs",), ("remote_shell",), ("remote_workspace_preserved",),
        fixture=recipe,
    )

DEFAULTS = {
    "worktrees_directory": "~/wt/{{repo}}/{{worktree}}",
    "copy_on_select": True,
    "automatic_check_updates": True,
    "enabled_agents": ["claude", "codex"],
    "agent_models": {},
    "max_agents_per_coordinator": 8,
    "resume_interrupted_work": True,
    "appearance": "system",
    "close_empty_workspaces": False,
    "close_empty_tabs": True,
    "allow_workspace_deletion": True,
}
case(
    "DEFAULT-001",
    "Saving an untouched profile persists all documented defaults",
    ("settings", "General"), ("save",),
    *(("config", key, value) for key, value in DEFAULTS.items()),
)

# Different chords make a field wired to its neighbor observable in the saved file.
shortcut_groups = (
    ("BIND-001", "search and commands", (
        ("find", "Find in Tab History", "ctrl+alt+a"),
        ("find_next", "Find Next", "ctrl+alt+b"),
        ("find_previous", "Find Previous", "ctrl+alt+c"),
        ("palette", "Command Palette", "ctrl+alt+d"),
        ("settings", "Settings", "ctrl+alt+e"),
        ("agent_integrations", "Agent Integrations", "ctrl+alt+f"),
    )),
    ("BIND-009", "workspaces and worktrees", (
        ("new_workspace", "New Workspace", "ctrl+alt+g"),
        ("open_workspace", "Open Workspace", "ctrl+alt+h"),
        ("new_worktree", "New Worktree", "ctrl+alt+i"),
        ("open_worktree", "Open Worktree", "ctrl+alt+j"),
        ("close_workspace", "Close Workspace", "ctrl+alt+k"),
    )),
    ("BIND-013", "tabs and panes", (
        ("new_tab", "New Tab", "ctrl+alt+l"),
        ("split_right", "Split Right", "ctrl+alt+m"),
        ("split_down", "Split Down", "ctrl+alt+n"),
        ("close_pane", "Close Pane", "ctrl+alt+o"),
    )),
)
for case_id, group, commands in shortcut_groups:
    steps = [("settings", "Keyboard")]
    for _, title, chord in commands:
        steps.append(("fill", title, chord))
    steps.append(("save",))
    steps += [("config", "bindings." + key, [chord]) for key, _, chord in commands]
    steps += [("relaunch",), ("settings", "Keyboard")]
    for _, title, chord in commands:
        steps += [("field_value", title, chord), ("fill", title, "")]
    steps.append(("save",))
    steps += [("config", "bindings." + key, []) for key, _, _ in commands]
    steps += [("relaunch",), ("settings", "Keyboard")]
    steps += [("field_value", title, "") for _, title, _ in commands]
    case(
        case_id, f"Keyboard settings persist assignments and explicit unbinding for {group}", *steps,
    )

model_roles = (("Coordinator", "coordinator"), ("Worker", "worker"),
               ("Reviewer", "reviewer"), ("Complex work", "complex_work"))
model_steps = [("settings", "Coordination")]
persisted_models = []
restored_models = []
for provider in ("Claude", "Codex"):
    provider_id = provider.lower()
    model_steps.append(("click", provider))
    restored_models.append(("click", provider))
    for label, key in model_roles:
        model = f"{provider_id}-{key.replace('_', '-')}-fixture"
        model_steps.append(("fill", label + " model", model))
        persisted_models.append(("config", f"agent_models.{provider_id}.{key}", model))
        restored_models.append(("field_value", label + " model", model))
case(
    "MODEL-001",
    "Both providers retain independent role-specific model choices across restart",
    *model_steps, ("save",), *persisted_models,
    ("relaunch",), ("settings", "Coordination"), *restored_models,
)

case(
    "INPUT-001",
    "Ordinary, control and Unicode keystrokes reach the raw PTY in order",
    ("probe", "sequence", "90"),
    ("probe_key", "x"),
    ("probe_key", "TAB"),
    ("probe_key", "ENTER"),
    ("probe_key", "ESCAPE"),
    ("probe_key", "ctrl+a"),
    ("probe_key", "ctrl+e"),
    ("probe_key", "ctrl+z"),
    ("probe_key", "日本語"),
    ("finish_probe",),
    ("probe_hex", "78090d1b01051ae697a5e69cace8aa9e"),
)

case(
    "IME-001",
    "Native preedit stays out of the PTY until its exact Unicode commit",
    ("probe",),
    ("begin_composition",),
    ("probe_no_input",),
    ("finish_composition", True),
    ("probe_hex", "c3a9"),
)
case(
    "IME-002",
    "Cancelling native preedit leaks no input and ordinary typing resumes",
    ("probe",),
    ("begin_composition",),
    ("probe_no_input",),
    ("finish_composition", False),
    ("probe_no_input",),
    ("probe_key", "x"),
    ("probe_hex", "78"),
)

case(
    "IME-003",
    "Real Japanese input keeps preedit out of the PTY and commits exact Hiragana",
    ("probe", "raw", "60"),
    ("input_source", "Japanese"),
    ("click", "Terminal", "terminal", 0),
    ("type", "kana"),
    ("key", "F6"),
    ("probe_no_input",),
    ("preedit_pixels",),
    ("key", "ENTER"),
    ("probe_hex", "e3818be381aa"),
    ("restore_input_source",),
    fixture="native-japanese-input",
)
case(
    "IME-004",
    "Cancelling real Japanese preedit leaks no PTY bytes and ordinary input resumes",
    ("probe", "raw", "60"),
    ("input_source", "Japanese"),
    ("click", "Terminal", "terminal", 0),
    ("type", "kana"),
    ("probe_no_input",),
    ("preedit_pixels",),
    ("key", "ESCAPE"),
    ("probe_no_input",),
    ("restore_input_source",),
    ("click", "Terminal", "terminal", 0),
    ("probe_key", "x"),
    ("probe_hex", "78"),
    fixture="native-japanese-input",
)

for number, split in ((1, False), (2, True)):
    actions = [("resize", 1000, 660)]
    if split:
        actions += [("command", "Split Right"), ("count", "panes", 2)]
    case(
        f"GEOM-{number:03}",
        "Native resize updates PTY geometry and preserves " + ("split panes" if split else "the shell"),
        *actions,
        ("remember_pids",),
        ("remember_layout",),
        ("geometry_probe",),
        ("resize", 900, 580),
        ("geometry_changed",),
        ("same_layout",),
        ("same_pids",),
    )

LONG_TAB_NAME = ("Review 日本語 " + "long workspace notes " * 8).rstrip()
case(
    "LONG-001",
    "A long Unicode tab title stays accessible and survives client relaunch",
    ("resize", 900, 580),
    ("remember_layout",),
    ("remember_pids",),
    ("clipboard", LONG_TAB_NAME),
    ("context", "Tab 1"),
    ("click", "Rename"),
    ("fill", "Tab name", LONG_TAB_NAME),
    ("field_value", "Tab name", LONG_TAB_NAME),
    ("key", "ENTER"),
    ("tab_name", LONG_TAB_NAME),
    ("target_visible", LONG_TAB_NAME, "button"),
    ("run_focused", "printf long-title-focus"),
    ("output", "long-title-focus"),
    ("relaunch",),
    ("target_visible", LONG_TAB_NAME, "button"),
    ("same_layout",),
    ("same_pids",),
    behavior_ids=("rendering",),
)

for i, (source, destination) in enumerate((("Tab 1", "Tab 2"), ("Tab 2", "Tab 1")), 1):
    case(
        f"DRAG-{i:03}",
        f"Drag {source} over {destination} preserves processes",
        ("command", "New Tab"),
        ("key", "ESCAPE"),
        ("count", "tabs", 2),
        ("count", "panes", 2),
        ("remember_tab_order",),
        ("remember_pids",),
        ("drag", source, destination, 0.75 if i == 1 else 0.25),
        ("count", "tabs", 2),
        ("tab_order_reversed",),
        ("same_pids",),
    )

case(
    "INPUT-009",
    "A physical key press and release reach the PTY keyboard protocol",
    ("probe", "keyboard"),
    ("probe_key", "x"),
    ("probe_key_events",),
)
case(
    "MOUSE-001",
    "A physical click sends mouse press and release to the PTY",
    ("probe", "mouse"),
    ("click", "Terminal", "terminal"),
    ("probe_mouse_events",),
)

for i, (key, value, tabs, workspaces) in enumerate(
    (
        ("close_empty_tabs", False, 1, 1),
        ("close_empty_tabs", True, 0, 1),
        ("close_empty_workspaces", True, 0, 0),
    ),
    1,
):
    case(
        f"LIFECFG-{i:03}",
        f"{key}={value} controls the last pane lifecycle",
        ("write_config", f"{key} = {str(value).lower()}\n"),
        ("relaunch",),
        ("chord", "ctrl+shift+w"),
        ("count", "panes", 0),
        ("count", "tabs", tabs),
        ("count", "workspaces", workspaces),
        *((("visible", "No terminals"),) if workspaces else ()),
        ("click", "New Terminal" if tabs else "New Tab" if workspaces else "Open Terminal", "button"),
        ("count", "panes", 1),
        ("run_focused", "printf empty-state-restored"),
        ("output", "empty-state-restored"),
    )

case(
    "PALETTE-001",
    "Cancelling a filtered command leaves the layout and keyboard focus intact",
    ("remember_layout",),
    ("chord", "ctrl+shift+p"),
    ("fill", "Search commands, workspaces, tabs, and panes", "no-such-command-7031"),
    ("visible", "No matching commands"),
    ("fill", "Search commands, workspaces, tabs, and panes", "Split R"),
    ("visible", "Split Right"),
    ("absent", "No matching commands"),
    ("key", "ESCAPE"),
    ("absent", "Search commands, workspaces, tabs, and panes"),
    ("run_focused", "printf palette-returned-focus"),
    ("output", "palette-returned-focus"),
    ("same_layout",),
)

# Full integration cases use prepared external worlds, then perform real UI actions.
INTEGRATION = [
    (
        "RECOVERY-001",
        "stopped-coordinator",
        [("click", "Recover Conversation…"), ("visible", "Recover Coordinator")],
    ),
    (
        "RECOVERY-003",
        "codex-conversations",
        [
            ("click", "Recover Conversation…"),
            ("visible", "Jam coordinator"),
            ("click", "Cancel"),
            ("visible", "Coordinator stopped"),
        ],
    ),
    (
        "RECOVERY-004",
        "stopped-coordinator",
        [
            ("target_visible", "Resume", "button"),
            ("suspend_daemon",),
            ("click", "Resume", "button"),
            ("visible", "Resuming agent…", 5),
            ("no_control", "Recover Conversation…", "button"),
            ("resume_daemon",),
            ("visible", "fixture-agent-resumed"),
        ],
    ),
    (
        "RECOVERY-005",
        "provider-launch-failed",
        [("visible", "Resume"), ("visible", "fixture-launch-error")],
    ),
    (
        "USAGE-001",
        "usage-two-providers",
        [("target_visible", "Show Codex usage details", "button"),
         ("target_visible", "Show Claude usage details", "button"),
         ("no_control", "Show usage details", "button"), ("visible", "5h"),
         ("click", "Show Claude usage details", "button"), ("visible", "Extra usage"),
         ("visible", "60%"), ("visible", "300 / 500 EUR"), ("click", "Done", "button"),
         ("click", "Show Codex usage details", "button"), ("visible", "43 credits"),
         ("click", "Done", "button")],
    ),
    ("USAGE-002", "usage-weekly", [("visible", "7d")]),
    (
        "USAGE-003",
        "usage-unknown-account",
        [
            ("click", "Show Codex usage details", "button"),
            ("visible", "Codex usage"),
            ("visible", "Account identity unavailable. Refresh usage after signing in."),
            ("absent", "Use free reset"),
            ("no_control", "Use reset…", "button"),
        ],
    ),
    ("USAGE-004", "usage-no-sessions", [("absent", "Show usage details")]),
    (
        "USAGE-005",
        "usage-auth-error",
        [
            ("visible", "Login required"),
            ("no_control", "Show Codex usage details", "button"),
            ("click", "Login required"),
            ("absent", "Codex usage"),
            ("run", "printf usage-auth-shell-alive"),
            ("output", "usage-auth-shell-alive"),
        ],
    ),
    (
        "UPDATE-004",
        "update-available",
        [
            ("click", "Upgrade options"),
            ("click", "Skip This Version", "menu"),
            ("absent", "Upgrade available"),
            ("relaunch",),
            ("absent", "Upgrade available"),
        ],
    ),
    (
        "UPDATE-007",
        "update-bad-signature",
        [("settings", "General"), ("click", "Check for Updates…", "button"),
         ("click", "Details", "disclosure"), ("visible", "signature")],
    ),
    ("UPDATE-008", "update-bad-checksum", [
        ("click", "Upgrade available"), ("click", "Details", "disclosure"), ("visible", "checksum")]),
    ("UPDATE-009", "update-download-failed", [
        ("remember_pids",), ("remember_layout",),
        ("click", "Upgrade available"), ("click", "Details", "disclosure"),
        ("visible", "http status: 503"), ("click", "Cancel"),
        ("installed_version", "0.0.4"), ("same_layout",), ("same_pids",)]),
    (
        "UPDATE-010",
        "update-available",
        [
            ("run", "printf x >> update-executions"),
            ("remember_layout",),
            ("remember_client",),
            ("click", "Upgrade available"),
            ("enabled", "Upgrade and Restart", "button"),
            ("click", "Upgrade and Restart", "button"),
            ("installed_version", "0.0.5"),
            ("client_restarted",),
            ("visible", "Open Release Notes"),
            ("same_layout",),
            ("file_text", "update-executions", "x"),
        ],
    ),
    (
        "UPDATE-011",
        "update-interrupted",
        [
            ("remember_layout",),
            ("remember_pids",),
            ("click", "Recover…"),
            ("click", "Recover", "button"),
            ("absent", "Recover Interrupted Upgrade"),
            ("installed_version", "0.0.4"),
            ("same_layout",),
            ("same_pids",),
        ],
    ),
    (
        "UPDATE-012",
        "update-rollback",
        [
            ("run", "printf x >> rollback-executions"),
            ("remember_layout",),
            ("click", "Upgrade available"),
            ("enabled", "Upgrade and Restart", "button"),
            ("click", "Upgrade and Restart", "button"),
            ("upgrade_rolled_back",),
            ("installed_version", "0.0.4"),
            ("relaunch",),
            ("same_layout",),
            ("file_text", "rollback-executions", "x"),
            ("run", "printf y >> rollback-executions"),
            ("file_text", "rollback-executions", "xy"),
        ],
    ),
    (
        "WT-006",
        "dirty-checkout",
        [
            ("context", "Fixture checkout"),
            ("click", "Delete Checkout…"),
            ("visible", "Delete"),
            ("click", "Cancel"),
            ("file_exists", "../Fixture checkout/dirty.txt"),
        ],
    ),
    (
        "WT-007",
        "checkout-deletion-disabled",
        [("context", "Fixture checkout"), ("absent", "Delete Checkout…")],
    ),
    (
        "WT-008",
        "existing-checkouts",
        [
            ("command", "Open Worktree"),
            ("fill", "Filter by branch or path", "feature/existing"),
            ("visible", "feature/existing"),
        ],
    ),
    (
        "WT-009",
        "existing-checkouts",
        [
            ("command", "Open Worktree"),
            ("fill", "Filter by branch or path", "feature/existing"),
            ("enabled", "Open", "button"),
            ("key", "ENTER"),
            ("count", "workspaces", 2),
        ],
    ),
    ("GIT-001", "git-diff", [("visible", "+3"), ("visible", "−2")]),
    ("GIT-002", "github-review", [("visible", "#42")]),
    ("GIT-003", "gitlab-review", [("visible", "!42")]),
    (
        "AGENT-006",
        "provider-detected",
        [
            ("command", "Agent Integrations"),
            ("visible", "Install"),
            ("click", "integration.claude.install"),
            ("visible", "Installed"),
            ("target_visible", "integration.claude.remove"),
        ],
    ),
    (
        "AGENT-007",
        "provider-installed",
        [
            ("command", "Agent Integrations"),
            ("visible", "Installed"),
            ("click", "integration.claude.remove"),
            ("target_visible", "integration.claude.install"),
        ],
    ),
    (
        "AGENT-008",
        "provider-foreign",
        [
            ("command", "Agent Integrations"),
            ("visible", "will be preserved"),
            ("disabled", "integration.claude.install"),
            (
                "home_file_text",
                ".claude/skills/jam/SKILL.md",
                "User-owned foreign skill. Preserve these bytes.\n",
            ),
        ],
    ),
]
for id, recipe, steps in INTEGRATION:
    if id.startswith("RECOVERY-"):
        steps = [("click", "Coordinator", "row"), *steps]
    behaviors = {"USAGE": ("accounts",), "UPDATE": ("update-settings",)}
    mapped = behaviors.get(id.split("-")[0], ())
    if id == "UPDATE-004":
        mapped += ("update-notices",)
    if id in {"WT-008", "WT-009"}:
        mapped = ("creation",)
    case(id, recipe.replace("-", " ") + " external user workflow", *steps, fixture=recipe,
         behavior_ids=mapped)

case(
    "REMOTE-014",
    "Enabling persistence changes the remote OS setting without restarting its sessions",
    ("remote_shell",),
    ("remote_linger", "no"),
    ("remember_remote_workspace",),
    ("visible", "Session persistence warning for Fixture", 60),
    ("click", "Session persistence warning for Fixture", "button"),
    ("enabled", "Enable Persistence", "button"),
    ("click", "Enable Persistence", "button"),
    ("remote_linger", "yes"),
    ("absent", "Session persistence warning for Fixture"),
    ("remote_workspace_preserved",),
    ("remote_shell",),
    fixture="remote-persistence-disabled",
)

case(
    "MULTI-001",
    "Two independent clients share live terminals; closing one preserves the other",
    ("remember_layout",),
    ("remember_pids",),
    ("open_client", "second"),
    ("count", "workspaces", 1),
    ("count", "tabs", 1),
    ("count", "panes", 1),
    ("same_layout",),
    ("same_pids",),
    ("run", "printf second-client-alive; printf x >> shared-client-executions"),
    ("use_client", "primary"),
    ("visible", "second-client-alive"),
    ("close_client", "second"),
    ("run", "printf primary-client-alive; printf y >> shared-client-executions"),
    ("output", "primary-client-alive"),
    ("file_text", "shared-client-executions", "xy"),
    ("same_layout",),
    ("same_pids",),
)
case(
    "MULTI-002",
    "Saving settings in another client invalidates the first client's open draft",
    ("remember_pids",),
    ("config_default", "copy_on_select", True),
    ("settings", "General"),
    ("open_client", "second"),
    ("settings", "General"),
    ("click", "Copy text on selection", "toggle"),
    ("save",),
    ("config", "copy_on_select", False),
    ("use_client", "primary"),
    ("visible", "Settings changed outside this window"),
    ("disabled", "Save"),
    ("click", "Cancel", "button"),
    ("settings", "General"),
    ("save",),
    ("config", "copy_on_select", False),
    ("close_client", "second"),
    ("same_pids",),
)
case(
    "MULTI-003",
    "Tabs created and renamed in separate clients converge without replacing their shells",
    ("open_client", "second"),
    ("command", "New Tab"),
    ("count", "tabs", 2),
    ("remember_layout",),
    ("remember_pids",),
    ("use_client", "primary"),
    ("target_visible", "Tab 2", "button"),
    ("context", "Tab 2", "button"),
    ("click", "Rename", "menu"),
    ("fill", "Tab name", "Shared client tab"),
    ("key", "ENTER"),
    ("tab_name", "Shared client tab"),
    ("use_client", "second"),
    ("target_visible", "Shared client tab", "button"),
    ("same_layout",),
    ("same_pids",),
    ("close_client", "second"),
    ("same_layout",),
    ("same_pids",),
)

case(
    "MULTI-004",
    "The focused client owns shared PTY geometry without inactive window resize churn",
    ("resize", 1000, 660),
    ("remember_layout",),
    ("remember_pids",),
    ("geometry_probe", 120),
    ("geometry_record", "primary"),
    ("open_client", "second"),
    ("resize", 900, 580),
    ("geometry_differs", "primary"),
    ("geometry_record", "second"),
    ("use_client", "primary"),
    ("geometry_matches", "primary"),
    ("use_client", "second"),
    ("geometry_matches", "second"),
    ("close_client", "second"),
    ("geometry_matches", "primary"),
    ("geometry_stop",),
    ("same_layout",),
    ("same_pids",),
    ("run", "printf geometry-owner-restored"),
    ("output", "geometry-owner-restored"),
)

for number, scheduled in ((5, False), (6, True)):
    case(
        f"SERVER-{number:03}",
        ("A scheduled update runs after the last remote shell exits" if scheduled else
         "A forced server update restores layout without replaying shell commands"),
        ("remote_run", "printf x >> /home/fixture/project/server-executions"),
        ("context", "Fixture", "machine"),
        ("enabled", "Update Server…", "menu"),
        ("click", "Update Server…", "menu"),
        ("enabled", "Update When Sessions End" if scheduled else "Update and Restart", "button", 90),
        ("click", "Update When Sessions End" if scheduled else "Update and Restart", "button"),
        *([("remote_exit",)] if scheduled else []),
        ("remote_server_changed", "update"),
        ("remote_file_text", "server-executions", "x"),
        ("remote_run", "printf y >> /home/fixture/project/server-executions"),
        ("remote_file_text", "server-executions", "xy"),
        fixture="remote-update-available",
    )

case(
    "SERVER-007",
    "Restarting a remote server preserves layout and starts fresh working shells",
    ("remote_run", "printf x >> /home/fixture/project/restart-executions"),
    ("context", "Fixture", "machine"),
    ("enabled", "Restart Server…", "menu"),
    ("click", "Restart Server…", "menu"),
    ("visible", "Restart Server — Fixture"),
    ("visible", "1 running terminal"),
    ("click", "Cancel", "button"),
    ("remote_workspace_preserved",),
    ("context", "Fixture", "machine"),
    ("click", "Restart Server…", "menu"),
    ("enabled", "Restart Server", "button"),
    ("click", "Restart Server", "button"),
    ("remote_server_changed", "restart"),
    ("remote_file_text", "restart-executions", "x"),
    ("remote_run", "printf y >> /home/fixture/project/restart-executions"),
    ("remote_file_text", "restart-executions", "xy"),
    fixture="remote-connected",
)
case(
    "SERVER-008",
    "Cancelling a scheduled server update prevents replacement after sessions end",
    ("remote_run", "printf x >> /home/fixture/project/cancelled-update-executions"),
    ("context", "Fixture", "machine"),
    ("enabled", "Update Server…", "menu"),
    ("click", "Update Server…", "menu"),
    ("enabled", "Update When Sessions End", "button", 90),
    ("click", "Update When Sessions End", "button"),
    ("context", "Fixture", "machine"),
    ("enabled", "Cancel Scheduled Update", "menu"),
    ("click", "Cancel Scheduled Update", "menu"),
    ("context", "Fixture", "machine"),
    ("absent", "Cancel Scheduled Update"),
    ("key", "ESCAPE"),
    ("remote_exit",),
    ("remote_sessions_exited",),
    ("remote_server_stable", 10),
    ("remote_workspace_preserved", "exited"),
    ("remote_file_text", "cancelled-update-executions", "x"),
    fixture="remote-update-available",
)

for index, appearance in enumerate(("Light", "Dark"), 1):
    rendered_text = "NATIVE TERMINAL 7429"
    octal = "".join(f"\\{byte:03o}" for byte in rendered_text.encode())
    case(
        f"VISUAL-{index:03}",
        f"Actual {appearance.lower()} terminal pixels remain legible after reopening the client",
        ("resize", 900, 580),
        ("remember_pids",),
        ("remember_layout",),
        ("settings", "Appearance"),
        ("click", appearance),
        ("save",),
        ("config", "appearance", appearance.lower()),
        ("run", "printf '\\033[2J\\033[H" + octal + "\\n'"),
        ("visible", rendered_text),
        ("visual_text", rendered_text, appearance.lower()),
        ("relaunch",),
        ("visual_text", rendered_text, appearance.lower()),
        ("same_layout",),
        ("same_pids",),
        behavior_ids=("rendering",),
    )

case(
    "VISUAL-003",
    "Resizing preserves actual rendered terminal text and its live shell",
    ("resize", 1000, 660),
    ("remember_layout",),
    ("remember_pids",),
    ("run", "printf '\\033[2J\\033[H" + "".join(f"\\{b:03o}" for b in b"RENDER AFTER RESIZE 5837") + "\\n'"),
    ("visual_text", "RENDER AFTER RESIZE 5837"),
    ("resize", 900, 580),
    ("visual_text", "RENDER AFTER RESIZE 5837"),
    ("same_layout",),
    ("same_pids",),
    behavior_ids=("rendering",),
)

case(
    "UPDATE-013",
    "A new terminal in another client invalidates the prepared upgrade confirmation",
    ("click", "Upgrade available"),
    ("enabled", "Upgrade and Restart", "button"),
    ("open_client", "second"),
    ("command", "New Tab"),
    ("count", "tabs", 2),
    ("remember_layout",),
    ("remember_pids",),
    ("use_client", "primary"),
    ("click", "Upgrade and Restart", "button"),
    ("visible", "Sessions changed after confirmation"),
    ("installed_version", "0.0.4"),
    ("same_layout",),
    ("same_pids",),
    ("close_client", "second"),
    ("same_layout",),
    ("same_pids",),
    fixture="update-available",
)

case(
    "TERM-010",
    "Opening the requested directory does not show a spurious launch error",
    ("count", "workspaces", 1),
    ("run", "pwd; printf launch-directory-ready"),
    ("output", "launch-directory-ready"),
    ("output_repo",),
    ("absent", "Could not open the launch directory"),
)

for index, automatic in enumerate((False, True), 1):
    case(
        f"SELECT-{index:03}",
        f"copy_on_select={automatic} controls physical drag selection and explicit Copy",
        ("resize", 900, 580),
        ("remember_layout",),
        ("remember_pids",),
        ("settings", "General"),
        *([("click", "Copy text on selection", "toggle")] if not automatic else []),
        ("save",),
        ("config", "copy_on_select", automatic),
        ("run", "printf '\\033[2J\\033[H" + "".join(f"\\{b:03o}" for b in b"SELECTION") + "\\n'"),
        ("clipboard", "selection clipboard sentinel"),
        ("select_word", "SELECTION"),
        (("clipboard_equals", "SELECTION") if automatic else
         ("clipboard_stable", "selection clipboard sentinel")),
        ("copy",),
        ("clipboard_equals", "SELECTION"),
        ("same_layout",),
        ("same_pids",),
    )

case(
    "WT-010",
    "Cancelling checkout closure preserves files, layout and running terminals",
    ("remember_layout",),
    ("remember_pids",),
    ("context", "Fixture checkout"),
    ("click", "Close Workspace", "menu"),
    ("visible", "Close workspace?"),
    ("click", "Cancel", "button"),
    ("same_layout",),
    ("same_pids",),
    ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
    ("git_branch", "feature/existing"),
    fixture="dirty-checkout",
)
case(
    "WT-011",
    "Closing a checkout preserves its dirty files and branch",
    ("remember_pids",),
    ("context", "Fixture checkout"),
    ("click", "Close Workspace", "menu"),
    ("visible", "Close workspace?"),
    ("click", "Close", "button"),
    ("count", "workspaces", 1),
    ("count", "panes", 1),
    ("remaining_pids",),
    ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
    ("git_branch", "feature/existing"),
    ("run", "pwd"),
    ("output_repo",),
    fixture="dirty-checkout",
)
for number, reenable in ((14, False), (15, True)):
    steps = [
        ("remember_layout",),
        ("remember_pids",),
        ("settings", "General"),
        ("click", "Allow deleting checkout files", "toggle"),
        ("save",),
        ("config", "allow_workspace_deletion", False),
        ("context", "Fixture checkout"),
        ("target_visible", "Close Workspace", "menu"),
        ("absent", "Delete Checkout…"),
        ("key", "ESCAPE"),
        ("relaunch",),
        ("config", "allow_workspace_deletion", False),
        ("context", "Fixture checkout"),
        ("target_visible", "Close Workspace", "menu"),
        ("absent", "Delete Checkout…"),
        ("key", "ESCAPE"),
    ]
    if reenable:
        steps += [
            ("settings", "General"),
            ("click", "Allow deleting checkout files", "toggle"),
            ("save",),
            ("config", "allow_workspace_deletion", True),
            ("context", "Fixture checkout"),
            ("click", "Delete Checkout…", "menu"),
            ("visible", "Delete checkout?"),
            ("click", "Cancel", "button"),
        ]
    case(
        f"WT-{number:03}",
        ("Re-enabling checkout deletion restores its action without deleting on cancellation"
         if reenable else "Disabling checkout deletion removes its action across client relaunch"),
        *steps,
        ("same_layout",),
        ("same_pids",),
        ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
        ("git_branch", "feature/existing"),
        fixture="dirty-checkout",
    )

for number, confirm in ((12, False), (13, True)):
    steps = [
        ("remember_layout",),
        ("remember_pids",),
        ("context", "Fixture checkout"),
        ("click", "Delete Checkout…", "menu"),
        ("visible", "Delete checkout?"),
        ("click", "Delete", "button"),
        ("visible", "Force delete checkout?"),
        ("visible", "Uncommitted and untracked files will be permanently lost."),
    ]
    if confirm:
        steps += [
            ("click", "Force Delete", "button"),
            ("count", "workspaces", 1),
            ("count", "panes", 1),
            ("remaining_pids",),
            ("path_absent", "../Fixture checkout"),
            ("file_text", "tracked.txt", "first\nsecond\n"),
            ("run", "pwd"),
            ("output_repo",),
        ]
    else:
        steps += [
            ("click", "Cancel", "button"),
            ("same_layout",),
            ("same_pids",),
            ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
        ]
    case(
        f"WT-{number:03}",
        "Force deletion removes only the checkout and preserves its branch" if confirm
        else "Cancelling force deletion preserves dirty files, layout and running terminals",
        *steps,
        ("git_branch", "feature/existing"),
        fixture="dirty-checkout",
    )

for i, provider in enumerate(("Claude", "Codex"), 7):
    case(
        f"COORD-{i:03}",
        f"Start a {provider} coordinator through its workspace menu",
        ("context", "Fixture"),
        ("click", "Add Coordinator", "menu"),
        ("click", provider, "menu"),
        ("visible", "fixture-agent-resumed"),
        ("agent_field", "provider", provider.lower()),
        fixture="provider-detected",
    )

case(
    "COORD-009",
    "Closing the selected coordinator returns to its parent's active shell",
    ("click", "Fixture", "row"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("run", "slot=second"),
    ("click", "Coordinator", "row"),
    ("command", "Close Pane"),
    ("visible", "Close coordinator?"),
    ("click", "Cancel", "button"),
    ("target_visible", "Coordinator", "row"),
    ("count", "panes", 3),
    ("context", "Coordinator", "row"),
    ("disabled", "Resume", "menu"),
    ("target_visible", "Tint", "menu"),
    ("click", "Close Coordinator", "menu"),
    ("visible", "Close coordinator?"),
    ("click", "Close", "button"),
    ("no_control", "Coordinator", "row"),
    ("absent", "pane missing"),
    ("count", "workspaces", 1),
    ("count", "tabs", 2),
    ("count", "panes", 2),
    ("target_visible", "New Tab", "button"),
    ("run_focused", "printf '%s' \"$slot\" > after-coordinator-close"),
    ("file_text", "after-coordinator-close", "second"),
    fixture="single-coordinator",
)
case(
    "COORD-013",
    "A stopped coordinator resumes from its row menu and can be closed from the parent",
    ("click", "Coordinator", "row"),
    ("visible", "Coordinator stopped"),
    ("context", "Coordinator", "row"),
    ("enabled", "Resume", "menu"),
    ("click", "Resume", "menu"),
    ("visible", "fixture-agent-resumed"),
    ("click", "Fixture", "row"),
    ("run", "slot=parent"),
    ("context", "Coordinator", "row"),
    ("disabled", "Resume", "menu"),
    ("click", "Close Coordinator", "menu"),
    ("visible", "Close coordinator?"),
    ("click", "Close", "button"),
    ("no_control", "Coordinator", "row"),
    ("absent", "pane missing"),
    ("count", "panes", 1),
    ("run_focused", "printf '%s' \"$slot\" > after-background-close"),
    ("file_text", "after-background-close", "parent"),
    fixture="stopped-coordinator",
)
case(
    "COORD-010",
    "Resume retains the conversation without submitting input",
    ("remember_agent_session",),
    ("remember_provider_inputs",),
    ("settings", "Tasks and Agents"),
    ("click", "Pause"),
    ("visible", "Resume"),
    ("agent_field", "paused", True),
    ("click", "Resume"),
    ("agent_field", "paused", False),
    ("agent_field", "ready", True),
    ("same_agent_session",),
    ("provider_inputs_unchanged",),
    fixture="single-coordinator",
)
case(
    "COORD-011",
    "Instructions include the workspace's actual instruction file",
    ("settings", "Tasks and Agents"),
    ("click", "Instructions"),
    ("visible", "Fixture instruction: preserve user work."),
    fixture="single-coordinator",
)
case(
    "COORD-012",
    "Finished reviewed work is hidden until archived history is requested",
    ("settings", "Tasks and Agents"),
    ("absent", "Fixture task objective"),
    ("click", "Include archived"),
    ("visible", "Fixture task objective"),
    ("visible", "Archived · done"),
    fixture="archived-task",
)

USER_HOOK_SETTINGS = {
    "fixture_user_setting": {"keep": True},
    "hooks": {
        "SessionStart": [
            {
                "matcher": "",
                "hooks": [
                    {
                        "type": "command",
                        "command": "printf fixture-user-hook",
                    }
                ],
            }
        ]
    },
}
for index, (provider, settings_path) in enumerate(
    (("claude", ".claude/settings.json"), ("codex", ".codex/hooks.json")), 9
):
    case(
        f"AGENT-{index:03}",
        f"Installing and removing {provider} integration preserves the user's hooks and settings",
        ("command", "Agent Integrations"),
        ("click", f"integration.{provider}.install"),
        ("target_visible", f"integration.{provider}.remove"),
        ("home_json_contains", settings_path, USER_HOOK_SETTINGS),
        ("click", f"integration.{provider}.remove"),
        ("target_visible", f"integration.{provider}.install"),
        ("home_json_equals", settings_path, USER_HOOK_SETTINGS),
        fixture="provider-custom-hooks",
    )

# Reported identity is exercised by a foreground program, never by injecting
# daemon state or invoking a client callback.
for index, (reported, provider, label) in enumerate(
    (("codex", "codex", "Codex"), ("claude-code", "claude", "Claude")), 1
):
    case(
        f"IDENTITY-{index:03}",
        f"Reported {label} identity survives activity acknowledgement and clear",
        ("program_identity", reported),
        ("pane_field", "agent_provider", provider),
        ("pane_field", "agent_source", "reported"),
        ("pane_field", "agent_role", None),
        ("visible", label),
        ("program_phase", "done"),
        ("pane_field", "status", "done"),
        ("click", "Terminal", "terminal"),
        ("pane_field", "status", "unknown"),
        ("pane_field", "agent_provider", provider),
        ("visible", label),
        ("program_phase", "clear"),
        ("pane_field", "agent_provider", provider),
        ("program_phase", "exit"),
        ("pane_field", "agent_provider", None),
        ("pane_field", "agent_source", None),
        ("run", "printf identity-returned-to-shell"),
        ("output", "identity-returned-to-shell"),
        behavior_ids=("identity",),
    )

case(
    "IDENTITY-003",
    "A terminal title mentioning a provider does not register an agent",
    ("run", "printf '\\033]0;codex build report\\007'"),
    ("pane_field", "agent_provider", None),
    ("pane_field", "agent_source", None),
    ("pane_field", "agent_role", None),
    ("run", "printf title-is-not-an-agent"),
    ("output", "title-is-not-an-agent"),
    behavior_ids=("identity",),
)

case(
    "IDENTITY-004",
    "A client relaunch retains reported identity while a server restart clears it",
    ("remember_layout",),
    ("remember_pids",),
    ("program_identity", "codex"),
    ("pane_field", "agent_provider", "codex"),
    ("pane_field", "agent_source", "reported"),
    ("relaunch",),
    ("same_pids",),
    ("pane_field", "agent_provider", "codex"),
    ("pane_field", "agent_source", "reported"),
    ("restart_server",),
    ("same_layout",),
    ("pane_field", "agent_provider", None),
    ("pane_field", "agent_source", None),
    ("run", "printf restarted-plain-shell"),
    ("output", "restarted-plain-shell"),
    behavior_ids=("identity",),
)

case(
    "IDENTITY-005",
    "A registered coordinator shows its provider and role in the terminal header",
    ("click", "Coordinator", "row"),
    ("visible", "fixture-agent-resumed"),
    ("visible", "Codex · Coordinator"),
    ("agent_field", "provider", "codex"),
    ("registered_pane_fields", {"agent_provider": "codex", "agent_source": "registered",
                               "agent_role": "coordinator"}),
    behavior_ids=("identity",),
    fixture="single-coordinator",
)

# The local agent paste below also validates the PNG bytes and the queued input.
for case_id, kind, remote in (("IMAGE-002", "tiff", False), ("IMAGE-003", "png", True)):
    entry = "type_shell_command" if kind == "tiff" else "type_terminal"
    case(
        case_id,
        f"{kind.upper()} paste writes a private image on the {'remote' if remote else 'local'} host",
        *((("remote_shell",),) if remote else (("run", "true"),)),
        ("clipboard_image", kind, True, False),
        (entry, "printf '%s\\n' "),
        ("paste",),
        (entry, "queued-after-image > image-path.txt"),
        ("key", "ENTER"),
        ("image_paste_result", kind, remote),
        fixture="remote-connected" if remote else None,
        behavior_ids=("images",),
    )

case(
    "IMAGE-004",
    "Control-V in a reported agent pane pastes the image before queued input",
    ("program_identity", "codex", "image-arguments"),
    ("pane_field", "agent_source", "reported"),
    ("clipboard_image", "png", True, False),
    ("chord", "ctrl+v"),
    ("type_terminal", "queued-after-image"),
    ("key", "ENTER"),
    ("image_paste_result", "png", False),
    behavior_ids=("images", "identity"),
)

case(
    "IMAGE-005",
    "Oversized clipboard image is rejected without typing into the terminal",
    ("probe",),
    ("clipboard_image", "png", True, True),
    ("paste",),
    ("visible", "Clipboard image is too large"),
    ("probe_no_input",),
    ("probe_key", "x"),
    ("probe_hex", "78"),
    behavior_ids=("images",),
)

case(
    "IMAGE-006",
    "A server without image capability leaves its terminal usable",
    ("remote_shell",),
    ("clipboard_image", "png", True, False),
    ("paste",),
    ("visible", "Image pasting needs an updated Jam server on this machine"),
    ("remote_shell", "printf image-error-shell-usable"),
    ("remote_workspace_preserved",),
    fixture="remote-limited",
    behavior_ids=("images",),
)

case(
    "CREATE-001",
    "Failed worktree creation can be retried once after its base ref is repaired",
    ("command", "New Worktree"),
    ("fill", "Branch name", "creation-retry"),
    ("fill", "Base revision", "repairable-base"),
    ("click", "Create", "button"),
    ("enabled", "Retry", "button"),
    ("enabled", "Dismiss", "button"),
    ("settle_count", "workspaces", 1),
    ("git_no_branch", "creation-retry"),
    ("git_update_ref", "repairable-base"),
    ("click", "Retry", "button"),
    ("created_workspace", "wt/Project ü with spaces/creation-retry", False),
    ("run", "printf new-worktree-ready > creation-result.txt"),
    ("home_file_text", "wt/Project ü with spaces/creation-retry/creation-result.txt", "new-worktree-ready"),
    ("settle_count", "workspaces", 2),
    ("git_branch", "creation-retry"),
    behavior_ids=("creation",),
)

case(
    "CREATE-002",
    "Dismissing a failed worktree restores the previous usable terminal",
    ("remember_layout",),
    ("remember_pids",),
    ("command", "New Worktree"),
    ("fill", "Branch name", "creation-dismiss"),
    ("fill", "Base revision", "invalid-creation-base"),
    ("click", "Create", "button"),
    ("enabled", "Retry", "button"),
    ("click", "Dismiss", "button"),
    ("absent", "Retry"),
    ("same_layout",),
    ("same_pids",),
    ("git_no_branch", "creation-dismiss"),
    ("run", "printf creation-dismissed"),
    ("output", "creation-dismissed"),
    behavior_ids=("creation",),
)

case(
    "CREATE-003",
    "A capability-limited remote creates one workspace in the remote home",
    ("remote_shell",),
    ("command", "New Workspace"),
    ("created_workspace", "/home/fixture", True),
    ("visible", "fixture@jam-fixture:~$", 90),
    ("type_shell_command", "printf '%s:%s' \"$PWD\" remote-creation-ready > /home/fixture/project/creation-result.txt"),
    ("key", "ENTER"),
    ("remote_file_text", "creation-result.txt", "/home/fixture:remote-creation-ready"),
    fixture="remote-limited",
    behavior_ids=("creation", "creation-recovery"),
)

case(
    "TAKEOVER-002",
    "A legacy server keeps its shells after cancellation and replaces them on explicit takeover",
    ("visible", "Takeover required", 60),
    ("context", "Fixture", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("visible", "Take over the server on Fixture?"),
    ("visible", "Running terminals will stop"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Cancel", "button"),
    ("remote_workspace_preserved",),
    ("remote_server_stable", 2),
    ("visible", "Takeover required", 60),
    ("context", "Fixture", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Take Over and Reconnect", "button"),
    ("visible", "Remote project", 120),
    ("click", "Remote project", "row"),
    ("remote_server_changed", "takeover"),
    ("remote_file_text", "takeover-executions", "x"),
    ("remote_shell", "printf y >> takeover-executions"),
    ("remote_file_text", "takeover-executions", "xy"),
    fixture="remote-legacy",
    behavior_ids=("takeover",),
)

case(
    "DIAG-001",
    "Inspecting an unresponsive local server preserves its daemon and live shell",
    ("remember_layout",),
    ("remember_pids",),
    ("suspend_daemon",),
    ("server_unresponsive",),
    ("click", "Local", "machine"),
    ("absent", "Server — Local"),
    ("context", "Local", "machine"),
    # The connection timeout inserts this status above Server Details in the open menu.
    ("visible", "Offline", 60),
    ("absent", "Take Over Server…"),
    ("absent", "Server update required"),
    ("disabled", "Restart Server…", "menu"),
    ("click", "Server Details…", "menu"),
    ("visible", "Server — Local"),
    ("visible", "without stopping running sessions"),
    ("visible", "Local server is not responding"),
    ("enabled", "Retry", "button"),
    ("click", "Retry", "button"),
    ("enabled", "Retry", "button"),
    ("visible", "without stopping running sessions"),
    ("resume_daemon",),
    ("absent", "Server — Local"),
    ("same_layout",),
    ("same_pids",),
    ("run", "printf daemon-recovered-without-restart"),
    ("output", "daemon-recovered-without-restart"),
    behavior_ids=("diagnostics",),
)

case(
    "DIAG-002",
    "A broken SSH path exposes inspection and Retry without enabling destructive actions",
    ("remote_shell",),
    ("peer_transport", True),
    ("visible", "Server unavailable", 60),
    ("context", "Fixture", "machine"),
    ("disabled", "Update Server…", "menu"),
    ("disabled", "Restart Server…", "menu"),
    ("absent", "Take Over Server…"),
    ("click", "Server Details…", "menu"),
    ("visible", "Server — Fixture"),
    ("visible", "without stopping running sessions"),
    ("enabled", "Retry", "button"),
    ("click", "Retry", "button"),
    ("enabled", "Retry", "button"),
    ("remote_workspace_preserved",),
    ("remote_server_stable", 2),
    ("peer_transport", False),
    ("absent", "Server — Fixture", 90),
    ("remote_shell",),
    ("remote_workspace_preserved",),
    fixture="remote-creation-transport",
    behavior_ids=("diagnostics",),
)

case(
    "UPDATE-SETTINGS-001",
    "Settings prepares and cancels one managed upgrade sheet",
    ("remember_layout",),
    ("remember_pids",),
    ("settings", "General"),
    ("click", "Check for Updates…", "button"),
    ("visible", "0.0.5 is available"),
    ("enabled", "Upgrade…", "button"),
    ("click", "Upgrade…", "button"),
    ("single_sheet", "Jam 0.0.5"),
    ("enabled", "Upgrade and Restart", "button"),
    ("click", "Cancel", "button"),
    ("no_control", "Upgrade and Restart", "button"),
    ("installed_version", "0.0.4"),
    ("same_layout",),
    ("same_pids",),
    fixture="update-available",
    behavior_ids=("update-settings",),
)

case(
    "ACCOUNT-001",
    "A configured login appears without any active agent session",
    ("target_visible", "Show Codex usage details", "button"),
    ("no_control", "Show usage details", "button"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("visible", "fixture@example.invalid"),
    ("target_visible", "Done", "button"),
    ("key", "ESCAPE"),
    ("pane_field", "agent_provider", None),
    ("run", "printf configured-account-shell-usable"),
    ("output", "configured-account-shell-usable"),
    fixture="usage-configured-login",
    behavior_ids=("accounts",),
)

for index, mode in enumerate(("complete", "timeout"), 1):
    case(
        f"RENDER-{index:03}",
        "Synchronized output hides partial redraws" if mode == "complete"
        else "An unterminated synchronized redraw releases its frame after the deadline",
        ("remember_pids",),
        ("synchronized_frames", mode),
        ("run", "printf input-after-synchronized-output"),
        ("output", "input-after-synchronized-output"),
        ("same_pids",),
        behavior_ids=("rendering",),
    )

case(
    "RENDER-003",
    "A focused terminal renders steady, blinking and concealed cursor states",
    ("remember_pids",),
    ("cursor_frames",),
    ("run", "printf input-after-cursor-changes"),
    ("output", "input-after-cursor-changes"),
    ("same_pids",),
    behavior_ids=("rendering",),
)

case(
    "SIDEBAR-001",
    "A narrow inset sidebar keeps the status legible beside a long machine name",
    ("remote_shell",),
    ("resize", 840, 560),
    ("peer_transport", True),
    ("visible", "Server unavailable", 60),
    ("sidebar_status_pixels", "Fixture diagnostics with a name that exceeds the narrow sidebar",
     "Server unavailable"),
    ("peer_transport", False),
    ("remote_shell",),
    ("absent", "Server unavailable"),
    ("remote_workspace_preserved",),
    fixture="remote-long-sidebar",
    behavior_ids=("rendering", "diagnostics"),
)

for index, interrupted in enumerate((False, True), 4):
    case(
        f"CREATE-{index:03}",
        "An interrupted creation resumes its existing operation after Retry" if interrupted
        else "A pending worktree becomes one selected workspace with a usable terminal",
        ("hold_worktree_checkout",),
        ("command", "New Worktree"),
        ("fill", "Branch name", "pending-creation"),
        ("fill", "Base revision", "HEAD"),
        ("click", "Create", "button"),
        ("checkout_pending",),
        ("visible", "Opening workspace"),
        *((("suspend_daemon",), ("visible", "Retry", 35), ("resume_daemon",))
          if interrupted else ()),
        ("release_worktree_checkout",),
        *((("click", "Retry", "button"),) if interrupted else ()),
        ("created_workspace", "wt/Project ü with spaces/pending-creation", False),
        ("absent", "Opening workspace"),
        ("run", "printf pending-worktree-ready > creation-result.txt"),
        ("home_file_text", "wt/Project ü with spaces/pending-creation/creation-result.txt",
         "pending-worktree-ready"),
        ("settle_count", "workspaces", 2),
        behavior_ids=("creation", "creation-recovery") if interrupted else ("creation",),
    )

case(
    "CLOSE-001",
    "A workspace with no live terminals closes without a confirmation",
    ("write_config", "close_empty_tabs = false\nclose_empty_workspaces = false\n"),
    ("relaunch",),
    ("type_terminal", "exit"),
    ("key", "ENTER"),
    ("live_panes", 0),
    ("visible", "Start Shell"),
    ("count", "workspaces", 1),
    ("command", "Close Workspace"),
    ("count", "workspaces", 0),
    ("absent", "Close project and its open worktrees?"),
    ("settle_count", "workspaces", 0),
    ("file_text", "tracked.txt", "first\nsecond\n"),
    behavior_ids=("focus-close",),
)

for index, world in enumerate(("dirty-checkout", "single-coordinator"), 2):
    child = world == "dirty-checkout"
    case(
        f"CLOSE-{index:03}",
        "A live worktree requires confirmation before closing an empty project"
        if child else "A live coordinator requires confirmation before closing its otherwise empty project",
        ("write_config", "close_empty_tabs = false\nclose_empty_workspaces = false\n"),
        ("relaunch",),
        ("click", "Fixture", "row"),
        ("type_terminal", "exit"),
        ("key", "ENTER"),
        ("visible", "Start Shell"),
        ("remember_pids",),
        ("live_panes", 1),
        ("context", "Fixture", "row"),
        ("click", "Close Workspace", "menu"),
        ("visible", "Close project and its open worktrees?"),
        ("click", "Cancel", "button"),
        ("same_pids",),
        ("context", "Fixture", "row"),
        ("click", "Close Workspace", "menu"),
        ("visible", "Close project and its open worktrees?"),
        ("click", "Close", "button"),
        ("count", "workspaces", 0),
        ("settle_count", "workspaces", 0),
        ("settle_count", "panes", 0),
        ("file_text", "tracked.txt", "first\nsecond\n"),
        *((("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
           ("git_branch", "feature/existing")) if child else ()),
        fixture=world,
        behavior_ids=("focus-close",),
    )

case(
    "CLOSE-004",
    "A project and worktree with no live terminals close together without confirmation",
    ("write_config", "close_empty_tabs = false\nclose_empty_workspaces = false\n"),
    ("relaunch",),
    ("click", "Fixture checkout", "row"),
    ("type_terminal", "exit"),
    ("key", "ENTER"),
    ("live_panes", 1),
    ("click", "Fixture", "row"),
    ("type_terminal", "exit"),
    ("key", "ENTER"),
    ("live_panes", 0),
    ("count", "workspaces", 2),
    ("context", "Fixture", "row"),
    ("click", "Close Workspace", "menu"),
    ("count", "workspaces", 0),
    ("absent", "Close project and its open worktrees?"),
    ("settle_count", "workspaces", 0),
    ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
    ("git_branch", "feature/existing"),
    fixture="dirty-checkout",
    behavior_ids=("focus-close",),
)

case(
    "IMAGE-007",
    "Control-V is delivered as ordinary terminal input outside an agent pane",
    ("probe",),
    ("clipboard_image", "png", True, False),
    ("chord", "ctrl+v"),
    ("probe_hex", "16"),
    behavior_ids=("images",),
)

case(
    "IMAGE-008",
    "A failed upload keeps prior files and leaves the terminal usable",
    ("block_clipboard_storage",),
    ("probe",),
    ("clipboard_image", "png", True, False),
    ("paste",),
    ("visible", "state/runtime directory must be an owned private directory"),
    ("probe_no_input",),
    ("clipboard_storage_unchanged",),
    ("probe_key", "x"),
    ("probe_hex", "78"),
    behavior_ids=("images",),
)

case(
    "CREATE-006",
    "Opening a local directory twice selects its one existing workspace",
    ("open_directory", "Opened folder ü"),
    ("created_workspace", "Opened folder ü", False),
    ("run", "printf preserved > open-result.txt"),
    ("home_file_text", "Opened folder ü/open-result.txt", "preserved"),
    ("remember_layout",),
    ("remember_pids",),
    ("open_directory", "Opened folder ü"),
    ("same_layout",),
    ("same_pids",),
    ("settle_count", "workspaces", 2),
    behavior_ids=("creation",),
)

case(
    "CREATE-007",
    "Opening a remote directory twice keeps one remote workspace",
    ("remote_shell", "mkdir -p /home/fixture/opened-directory"),
    ("open_workspace",),
    ("visible", "Open Remote Workspace"),
    ("fill", "Folder path", "/home/fixture/opened-directory"),
    ("click", "Go", "button"),
    ("enabled", "Open Workspace", "button"),
    ("click", "Open Workspace", "button"),
    ("created_workspace", "/home/fixture/opened-directory", True),
    ("open_workspace",),
    ("fill", "Folder path", "/home/fixture/opened-directory"),
    ("click", "Go", "button"),
    ("enabled", "Open Workspace", "button"),
    ("click", "Open Workspace", "button"),
    ("created_workspace", "/home/fixture/opened-directory", True),
    fixture="remote-connected",
    behavior_ids=("creation",),
)

case(
    "TAKEOVER-003",
    "A newer server offers a client upgrade and preserves its live sessions",
    ("visible", "Update Jam required", 60),
    ("context", "Fixture", "machine"),
    ("enabled", "Update Jam…", "menu"),
    ("absent", "Take Over Server…"),
    ("disabled", "Update Server…", "menu"),
    ("key", "ESCAPE"),
    ("click", "Upgrade available"),
    ("single_sheet", "Jam 0.0.5"),
    ("visible", "Fixture"),
    ("visible", "1 running terminal"),
    ("click", "Cancel", "button"),
    ("remote_workspace_preserved",),
    ("remote_server_stable", 2),
    fixture="update-required",
    behavior_ids=("takeover", "update-settings"),
)

case(
    "FOCUS-001",
    "A background agent's completion is acknowledged only when its tab gains focus",
    ("remember_pane",),
    ("program_identity", "codex", "done-on-file"),
    ("pane_field", "agent_source", "reported"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("release_program_completion",),
    ("remembered_pane_field", "status", "done"),
    ("run", "printf foreground-other-tab"),
    ("output", "foreground-other-tab"),
    ("remembered_pane_field", "status", "done"),
    ("click", "Tab 1", "button"),
    ("remembered_pane_field", "status", "unknown"),
    ("remembered_pane_field", "agent_provider", "codex"),
    ("program_phase", "exit"),
    ("remembered_pane_field", "agent_provider", None),
    behavior_ids=("focus-close", "identity"),
)

case(
    "FOCUS-002",
    "An inactive window keeps completion unread and repeating workspace selection acknowledges it",
    ("remember_pane",),
    ("program_identity", "codex", "done-on-file"),
    ("remembered_pane_field", "agent_source", "reported"),
    ("open_client", "second"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("remember_pids",),
    ("release_program_completion",),
    ("remembered_pane_field", "status", "done"),
    ("run", "printf second-window-keeps-focus"),
    ("output", "second-window-keeps-focus"),
    ("remembered_pane_field", "status", "done"),
    ("use_client", "primary"),
    ("click", "Tab 1", "button"),
    ("remembered_pane_field", "status", "unknown"),
    ("program_phase", "done"),
    ("remembered_pane_field", "status", "done"),
    ("click", "Project ü with spaces", "row"),
    ("remembered_pane_field", "status", "unknown"),
    ("remembered_pane_field", "agent_provider", "codex"),
    ("program_phase", "exit"),
    ("close_client", "second"),
    ("same_pids",),
    behavior_ids=("focus-close", "identity"),
)

case(
    "ACCOUNT-002",
    "The same configured login on two machines shares one account page",
    ("remote_shell",),
    ("usage_requests_from_both_hosts",),
    ("visible", "fixture@example.invalid"),
    ("visible", "Claude"),
    ("absent", "Next usage account"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("key", "ESCAPE"),
    ("context", "Fixture", "machine"),
    ("click", "Disconnect", "menu"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("absent", "Showing last known usage from Fixture."),
    ("key", "ESCAPE"),
    ("remote_workspace_preserved",),
    fixture="usage-remote-account",
    behavior_ids=("accounts",),
)

case(
    "ACCOUNT-003",
    "Distinct accounts retain separate selectable pages across hosts",
    ("remote_shell",),
    ("usage_requests_from_both_hosts",),
    ("visible", "second@example.invalid"),
    ("click", "Next usage account", "button"),
    ("visible", "fixture@example.invalid"),
    ("visible", "Claude"),
    ("click", "Previous usage account", "button"),
    ("visible", "second@example.invalid"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("key", "ESCAPE"),
    ("context", "Fixture", "machine"),
    ("click", "Disconnect", "menu"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Showing last known usage from Fixture."),
    ("visible", "25%"),
    ("key", "ESCAPE"),
    ("context", "Fixture", "machine"),
    ("click", "Reconnect", "menu"),
    ("remote_shell",),
    ("click", "Show Codex usage details", "button"),
    ("absent", "Showing last known usage from Fixture."),
    ("key", "ESCAPE"),
    ("remote_workspace_preserved",),
    fixture="usage-remote-other-account",
    behavior_ids=("accounts",),
)

case(
    "ACCOUNT-004",
    "One email shared by different organizations does not combine provider accounts",
    ("remote_shell",),
    ("usage_requests_from_both_hosts",),
    ("visible", "67%"),
    ("usage_page_cycle", ("67%", "25%", "38%")),
    ("remote_workspace_preserved",),
    fixture="usage-remote-other-organization",
    behavior_ids=("accounts",),
)

case(
    "ACCOUNT-005",
    "Disabling a provider hides its usage and leaves the other provider available",
    ("visible", "Claude"),
    ("visible", "Codex"),
    ("settings", "Agents"),
    ("click", "Claude", "toggle"),
    ("save",),
    ("config", "enabled_agents", ["codex"]),
    ("absent", "Claude"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("key", "ESCAPE"),
    ("run", "printf terminal-available-with-integration-disabled"),
    ("output", "terminal-available-with-integration-disabled"),
    fixture="usage-configured-login",
    behavior_ids=("accounts",),
)

case(
    "ACCOUNT-006",
    "Agents running under the same account on two machines share one usage details page",
    ("run", "bash -c 'exec -a codex /bin/sleep 180' & :"),
    ("remote_shell", "bash -c 'exec -a codex /bin/sleep 180' & :"),
    ("usage_requests_from_both_hosts",),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("visible", "fixture@example.invalid"),
    ("key", "ESCAPE"),
    ("absent", "Next usage account"),
    ("remote_workspace_preserved",),
    fixture="usage-remote-account",
    behavior_ids=("accounts",),
)

case(
    "ACCOUNT-007",
    "A rejected remote login shows its own error with no local authorization action",
    ("remote_shell",),
    ("usage_requests_from_both_hosts",),
    ("visible", "Login required"),
    ("no_control", "Show Codex usage details", "button"),
    ("click", "Login required"),
    ("absent", "Codex usage"),
    ("absent", "Allow Keychain Access"),
    ("click", "Next usage account", "button"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "25%"),
    ("absent", "Login required"),
    ("key", "ESCAPE"),
    ("remote_workspace_preserved",),
    fixture="usage-remote-auth-error",
    behavior_ids=("accounts",),
)

case(
    "TAKEOVER-004",
    "A replacement refused by the remote service rolls back to the previous server",
    ("visible", "Takeover required", 60),
    ("context", "Fixture", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Take Over and Reconnect", "button"),
    ("visible", "Try Again", 150),
    ("takeover_rolled_back",),
    ("remote_file_text", "takeover-executions", "x"),
    ("enabled", "Try Again", "button"),
    ("click", "Cancel", "button"),
    fixture="remote-takeover-failure",
    behavior_ids=("takeover",),
)

case(
    "TAKEOVER-005",
    "An interrupted remote installation requires explicit recovery before replacing its sessions",
    ("remote_run", "printf x >> recovery-executions"),
    ("interrupt_remote_install",),
    ("context", "Fixture", "machine"),
    ("click", "Update Server…", "menu"),
    ("enabled", "Update and Restart", "button", 90),
    ("click", "Update and Restart", "button"),
    ("visible", "Could not complete the server action.", 95),
    ("observed_interrupted_install",),
    ("remote_file_text", "recovery-executions", "x"),
    ("click", "Cancel", "button"),
    ("context", "Fixture", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("enabled", "Recover and Reconnect", "button", 90),
    ("visible", "Finish the interrupted server operation and reconnect"),
    ("absent", "Could not complete the server action."),
    ("remote_file_text", "recovery-executions", "x"),
    ("click", "Recover and Reconnect", "button"),
    ("remote_server_changed", "restart"),
    ("observed_recovered_install",),
    ("remote_file_text", "recovery-executions", "x"),
    ("remote_run", "printf y >> recovery-executions"),
    ("remote_file_text", "recovery-executions", "xy"),
    fixture="remote-update-available",
    behavior_ids=("takeover",),
)

case(
    "TAKEOVER-006",
    "A takeover confirmation expires when the inspected peer process changes",
    ("visible", "Takeover required", 60),
    ("context", "Fixture", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("restart_peer_outside_client",),
    ("click", "Take Over and Reconnect", "button"),
    ("visible", "Could not complete the server action.", 60),
    ("click", "Details", "disclosure"),
    ("visible", "The server changed. Inspect it again before taking over", 60),
    ("restarted_peer_preserved",),
    ("click", "Try Again", "button"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Take Over and Reconnect", "button"),
    ("visible", "Remote project", 120),
    ("click", "Remote project", "row"),
    ("remote_server_changed", "takeover"),
    ("remote_file_text", "takeover-executions", "x"),
    ("remote_shell", "printf y >> takeover-executions"),
    ("remote_file_text", "takeover-executions", "xy"),
    fixture="remote-legacy",
    behavior_ids=("takeover",),
)

case(
    "TAKEOVER-007",
    "Explicit local takeover replaces a foreign daemon and restores the saved workspace",
    ("visible", "Takeover required", 45),
    ("run", "printf x >> local-takeover-executions"),
    ("remember_layout",),
    ("remember_local_server",),
    ("context", "Local", "machine"),
    ("click", "Take Over Server…", "menu"),
    ("visible", "The server belongs to another Jam installation"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Take Over and Reconnect", "button"),
    ("local_server_replaced",),
    ("same_layout",),
    ("absent", "Daemon is preparing an upgrade", 0.25),
    ("absent", "Takeover required"),
    ("file_text", "local-takeover-executions", "x"),
    ("run", "printf y >> local-takeover-executions"),
    ("file_text", "local-takeover-executions", "xy"),
    fixture="update-foreign-server",
    behavior_ids=("takeover",),
)

case(
    "RENAME-001",
    "The inline tab editor replaces the old rendered label and returns focus",
    ("context", "Tab 1", "button"),
    ("click", "Rename", "menu"),
    ("fill", "Tab name", "BEFORE 9374"),
    ("key", "ENTER"),
    ("tab_name", "BEFORE 9374"),
    ("rendered_label", "BEFORE 9374", None, "BEFORE 9374", "button"),
    ("context", "BEFORE 9374", "button"),
    ("click", "Rename", "menu"),
    ("fill", "Tab name", "AFTER 2846"),
    ("rendered_label", "AFTER 2846", "BEFORE 9374", "Tab name", "field"),
    ("key", "ENTER"),
    ("tab_name", "AFTER 2846"),
    ("run_focused", "printf rename-returned-terminal-focus"),
    ("output", "rename-returned-terminal-focus"),
    behavior_ids=("rendering", "focus-close"),
)

case(
    "CREATE-008",
    "Completing a pending worktree keeps the workspace subsequently selected by the user",
    ("hold_worktree_checkout",),
    ("command", "New Worktree"),
    ("fill", "Branch name", "background-creation"),
    ("fill", "Base revision", "HEAD"),
    ("click", "Create", "button"),
    ("checkout_pending",),
    ("visible", "Opening workspace"),
    ("click", "Project ü with spaces", "row"),
    ("release_worktree_checkout",),
    ("created_workspace", "wt/Project ü with spaces/background-creation", False),
    ("run", "printf original-selection-kept > selection-result.txt"),
    ("file_text", "selection-result.txt", "original-selection-kept"),
    ("settle_count", "workspaces", 2),
    behavior_ids=("creation",),
)

case(
    "CREATE-009",
    "A remote checkout completed through a transport outage is found by explicit Retry",
    ("remote_shell",),
    ("hold_worktree_checkout", "remote"),
    ("command", "New Worktree"),
    ("fill", "Branch name", "transport-creation"),
    ("fill", "Base revision", "HEAD"),
    ("click", "Create", "button"),
    ("peer_checkout", "transport-creation"),
    ("visible", "Opening workspace"),
    ("peer_transport", True),
    ("visible", "Retry", 45),
    ("visible", "Server unavailable", 90),
    ("release_peer_checkout",),
    ("created_workspace", "/home/fixture/wt/project/transport-creation", True),
    ("peer_transport", False),
    ("enabled", "Retry", "button", 90),
    ("click", "Retry", "button"),
    ("absent", "Opening workspace"),
    ("enabled", "Terminal", "terminal", 90),
    ("visible", "fixture@jam-fixture:~/wt/project/transport-creation$", 90),
    ("click", "Terminal", "terminal"),
    ("type_shell_command", "pwd > /home/fixture/project/transport-result.txt"),
    ("key", "ENTER"),
    ("remote_file_text", "transport-result.txt", "/home/fixture/wt/project/transport-creation\n"),
    ("peer_checkout", "transport-creation"),
    ("remote_server_stable", 2),
    fixture="remote-creation-transport",
    behavior_ids=("creation", "creation-recovery"),
)

case(
    "CREATE-010",
    "Local New Workspace opens one ready terminal at the user's home",
    ("command", "New Workspace"),
    ("created_workspace", ".", False),
    ("run", "[ \"$PWD\" = \"$HOME\" ] && printf home-shell-ready > new-workspace.txt"),
    ("home_file_text", "new-workspace.txt", "home-shell-ready"),
    ("settle_count", "workspaces", 2),
    behavior_ids=("creation",),
)

case(
    "CREATE-011",
    "A pending checkout prevents reordering until the new workspace is ready",
    ("open_directory", "Second workspace"),
    ("created_workspace", "Second workspace", False),
    ("click", "Project ü with spaces", "row"),
    ("hold_worktree_checkout",),
    ("command", "New Worktree"),
    ("fill", "Branch name", "reorder-creation"),
    ("fill", "Base revision", "HEAD"),
    ("click", "Create", "button"),
    ("checkout_pending",),
    ("visible", "Opening workspace"),
    ("drag", "Second workspace", "Project ü with spaces", 0.5, 0.12, "row"),
    ("workspace_prefix", "Project ü with spaces", "Second workspace"),
    ("release_worktree_checkout",),
    ("created_workspace", "wt/Project ü with spaces/reorder-creation", False),
    ("drag", "Second workspace", "Project ü with spaces", 0.5, 0.12, "row"),
    ("workspace_prefix", "Second workspace", "Project ü with spaces"),
    ("settle_count", "workspaces", 3),
    ("run", "printf reordered-selection-ready > selected-workspace.txt"),
    ("home_file_text", "Second workspace/selected-workspace.txt", "reordered-selection-ready"),
    behavior_ids=("creation",),
)

for index, completed in enumerate((True, False), 12):
    branch = "restart-creation"
    created_path = "/home/fixture/wt/project/" + branch
    case(
        f"CREATE-{index:03}",
        "Retry finds a persisted checkout after the remote daemon restarts" if completed else
        "Retry refuses to resubmit an unconfirmed checkout after the remote daemon restarts",
        ("remote_shell",),
        ("hold_worktree_checkout", "remote"),
        ("command", "New Worktree"),
        ("fill", "Branch name", branch),
        ("fill", "Base revision", "HEAD"),
        ("click", "Create", "button"),
        ("peer_checkout", branch),
        ("peer_transport", True),
        ("visible", "Retry", 45),
        ("visible", "Server unavailable", 90),
        *((("release_peer_checkout",), ("created_workspace", created_path, True)) if completed else ()),
        ("restart_peer_outside_client",),
        ("peer_transport", False),
        ("enabled", "Retry", "button", 90),
        ("click", "Retry", "button"),
        *((
            ("absent", "Retry"),
            ("enabled", "Terminal", "terminal", 90),
            ("type_shell_command", "pwd > /home/fixture/project/restart-result.txt"),
            ("key", "ENTER"),
            ("remote_file_text", "restart-result.txt", created_path + "\n"),
            ("created_workspace", created_path, True),
        ) if completed else (
            ("visible", "The server restarted. Check the workspace list before starting again."),
            ("click", "Dismiss", "button"),
            ("remote_shell", "printf original-shell-recovered"),
            ("remote_server_changed", "restart"),
        )),
        ("peer_checkout", branch),
        fixture="remote-creation-transport",
        behavior_ids=("creation", "creation-recovery"),
    )

case(
    "CREATE-014",
    "Opening an existing remote worktree starts a shell in its selected branch",
    ("remote_shell", "git worktree add -b peer-existing /home/fixture/remote-existing HEAD"),
    ("command", "Open Worktree"),
    ("fill", "Filter by branch or path", "peer-existing"),
    ("visible", "peer-existing"),
    ("enabled", "Open", "button"),
    ("key", "ENTER"),
    ("created_workspace", "/home/fixture/remote-existing", True),
    ("enabled", "Terminal", "terminal", 90),
    ("type_shell_command", "{ pwd; git branch --show-current; } > /home/fixture/project/open-branch.txt"),
    ("key", "ENTER"),
    ("remote_file_text", "open-branch.txt", "/home/fixture/remote-existing\npeer-existing\n"),
    fixture="remote-creation-transport",
    behavior_ids=("creation",),
)

case(
    "CREATE-015",
    "A pending worktree protects the previous terminal from input during handoff",
    ("probe", "raw", "180"),
    ("hold_worktree_checkout",),
    ("command", "New Worktree"),
    ("fill", "Branch name", "isolated-handoff"),
    ("fill", "Base revision", "HEAD"),
    ("click", "Create", "button"),
    ("checkout_pending",),
    ("visible", "Opening workspace"),
    ("key", "ESCAPE"),
    ("probe_no_input",),
    ("release_worktree_checkout",),
    ("created_workspace", "wt/Project ü with spaces/isolated-handoff", False),
    ("run", "printf handed-off > creation-focus.txt"),
    ("home_file_text", "wt/Project ü with spaces/isolated-handoff/creation-focus.txt", "handed-off"),
    ("probe_no_input",),
    ("click", "Project ü with spaces", "row"),
    ("probe_key", "x"),
    ("probe_hex", "78"),
    behavior_ids=("creation", "focus-close"),
)

case(
    "UPDATE-SETTINGS-002",
    "A slow Settings download shows one progress sheet and can be cancelled",
    ("remember_layout",),
    ("remember_pids",),
    ("settings", "General"),
    ("click", "Check for Updates…", "button"),
    ("visible", "0.0.5 is available"),
    ("enabled", "Upgrade…", "button"),
    ("click", "Upgrade…", "button"),
    ("single_sheet", "Downloading and verifying the update…"),
    ("disabled", "Upgrade and Restart", "button"),
    ("click", "Cancel", "button"),
    ("no_control", "Upgrade and Restart", "button"),
    ("installed_version", "0.0.4"),
    ("same_layout",),
    ("same_pids",),
    fixture="update-slow-prepare",
    behavior_ids=("update-settings",),
)

case(
    "UPDATE-SETTINGS-003",
    "Update preparation routes a foreign live server to a takeover confirmation",
    ("remember_layout",),
    ("remember_pids",),
    ("settings", "General"),
    ("click", "Check for Updates…", "button"),
    ("visible", "0.0.5 is available"),
    ("enabled", "Upgrade…", "button"),
    ("click", "Upgrade…", "button"),
    ("visible", "Take over the server on Local?", 60),
    ("visible", "The server belongs to another Jam installation"),
    ("enabled", "Take Over and Reconnect", "button"),
    ("click", "Cancel", "button"),
    ("same_layout",),
    ("same_pids",),
    ("installed_version", "0.0.4"),
    fixture="update-foreign-server",
    behavior_ids=("update-settings", "takeover"),
)

case(
    "UPDATE-SETTINGS-004",
    "An unmanaged installation reports a release in Settings without offering an upgrade",
    ("remember_layout",),
    ("remember_pids",),
    ("settings", "General"),
    ("click", "Check for Updates…", "button"),
    ("visible", "0.0.5 is available"),
    ("disabled", "Upgrade…", "button"),
    ("no_control", "Upgrade and Restart", "button"),
    ("click", "Cancel", "button"),
    ("absent", "0.0.5 is available"),
    ("installed_version", "0.0.4"),
    ("same_layout",),
    ("same_pids",),
    fixture="update-unmanaged",
    behavior_ids=("update-settings",),
)

case(
    "UPDATE-SETTINGS-005",
    "An unavailable minimum client release leaves the newer server untouched",
    ("visible", "Update Jam required", 60),
    ("settings", "General"),
    ("enabled", "Check for Updates…", "button"),
    ("click", "Check for Updates…", "button"),
    ("visible", "This machine requires 0.0.5"),
    ("visible", "no matching published update is available"),
    ("absent", "Upgrade…"),
    ("click", "Cancel", "button"),
    ("remote_workspace_preserved",),
    ("remote_server_stable", 2),
    fixture="update-required-without-compatible-release",
    behavior_ids=("update-settings",),
)

case(
    "UPDATE-SETTINGS-006",
    "Settings offers an explicitly requested upgrade after the user skipped its notice",
    ("click", "Upgrade options"),
    ("click", "Skip This Version", "menu"),
    ("absent", "Upgrade available"),
    ("settings", "General"),
    ("visible", "0.0.5 is available"),
    ("enabled", "Upgrade…", "button"),
    ("click", "Upgrade…", "button"),
    ("single_sheet", "Jam 0.0.5"),
    ("enabled", "Upgrade and Restart", "button"),
    ("click", "Cancel", "button"),
    ("visible", "Automatically check for updates"),
    ("installed_version", "0.0.4"),
    fixture="update-available",
    behavior_ids=("update-settings", "update-notices"),
)

case(
    "UPDATE-SETTINGS-007",
    "Settings opens one recovery sheet for an actual unfinished app upgrade",
    ("remember_layout",),
    ("remember_pids",),
    ("click", "Recover…", "button"),
    ("enabled", "Recover", "button"),
    ("click", "Cancel", "button"),
    ("settings", "General"),
    ("click", "Recover Interrupted Upgrade…", "button"),
    ("single_sheet", "Recover Interrupted Upgrade"),
    ("enabled", "Recover", "button"),
    ("click", "Cancel", "button"),
    ("target_visible", "Recover Interrupted Upgrade…", "button"),
    ("installed_version", "0.0.4"),
    ("same_layout",),
    ("same_pids",),
    fixture="update-interrupted",
    behavior_ids=("update-settings",),
)

case(
    "UPDATE-SETTINGS-008",
    "A manual check on the current release briefly shows an inline confirmation",
    ("settings", "General"),
    ("absent", "Up to date"),
    ("click", "Check for Updates…", "button"),
    ("stable_visible", "Up to date", 1),
    ("absent", "Up to date", 5),
    ("enabled", "Check for Updates…", "button"),
    fixture="update-current",
    behavior_ids=("update-settings",),
)

case(
    "THEME-001",
    "Warm is applied only on Save and survives relaunch without changing dark appearance",
    ("settings", "Appearance"),
    ("click", "Dark"),
    ("click", "Midnight"),
    ("save",),
    ("config", "appearance", "dark"),
    ("theme_pixels", "midnight"),
    ("settings", "Appearance"),
    ("click", "Warm"),
    ("click", "Cancel"),
    ("theme_pixels", "cancelled", "midnight", "same"),
    ("settings", "Appearance"),
    ("click", "Warm"),
    ("save",),
    ("theme_pixels", "warm", "midnight", "different"),
    ("relaunch",),
    ("theme_pixels", "restored", "warm", "same"),
    ("config", "appearance", "dark"),
    ("settings", "Appearance"),
    ("click", "Midnight"),
    ("save",),
    ("theme_pixels", "restored-midnight", "midnight", "same"),
    ("run", "printf shell-survives-theme-changes"),
    ("output", "shell-survives-theme-changes"),
    behavior_ids=("theme-and-selection",),
)

case(
    "SELECT-003",
    "An untouched profile copies a native drag selection and its confirmation clears",
    ("run", "printf '\\033[2J\\033[H" + "".join(f"\\{b:03o}" for b in b"SELECTION") + "\\n'"),
    ("clipboard", "before-default-selection"),
    ("select_word", "SELECTION"),
    ("visible", "Copied to clipboard", 3),
    ("clipboard_equals", "SELECTION"),
    ("absent", "Copied to clipboard", 5),
    ("copy",),
    ("clipboard_equals", "SELECTION"),
    ("absent", "Copied to clipboard", 3),
    ("config_default", "copy_on_select", True),
    behavior_ids=("theme-and-selection",),
)

case(
    "LAYOUT-003",
    "A split previews geometry before an unavailable daemon can commit it",
    ("resize", 1100, 650),
    ("remember_pane",),
    ("remember_pids",),
    ("remember_terminal_width",),
    ("suspend_daemon",),
    ("chord", "ctrl+shift+e"),
    ("visible", "Starting terminal", 5),
    ("narrower_terminal",),
    ("resume_daemon",),
    ("count", "panes", 2),
    ("remaining_original_pids",),
    ("absent", "Starting terminal"),
    ("run_focused", "printf committed-split-terminal"),
    ("output", "committed-split-terminal"),
    behavior_ids=("optimistic-layout", "render-lifecycle"),
)

case(
    "LAYOUT-004",
    "A second tab appears before the daemon replies and becomes one live terminal",
    ("remember_pids",),
    ("suspend_daemon",),
    ("chord", "ctrl+shift+t"),
    ("target_visible", "Tab 2", "button"),
    ("visible", "Starting terminal", 5),
    ("resume_daemon",),
    ("count", "tabs", 2),
    ("count", "panes", 2),
    ("remaining_original_pids",),
    ("run", "printf optimistic-tab-now-live"),
    ("output", "optimistic-tab-now-live"),
    behavior_ids=("optimistic-layout",),
)

case(
    "LAYOUT-005",
    "Closing the bottom-right pane delivers the next input to its nearest sibling",
    ("resize", 1280, 560),
    ("chord", "ctrl+shift+e"),
    ("count", "panes", 2),
    ("remember_split_pane", "b"),
    ("click", "Terminal", "terminal", 1),
    ("chord", "ctrl+shift+o"),
    ("count", "panes", 3),
    ("click", "Terminal", "terminal", 2),
    ("chord", "ctrl+shift+w"),
    ("count", "panes", 2),
    ("run_focused", "printf 'NEAREST PANE %s' 3524"),
    ("remembered_output", "NEAREST PANE 3524"),
    behavior_ids=("optimistic-layout",),
)

case(
    "RECOVERY-009",
    "Opening a restored workspace shows pending startup until its shell is live",
    ("run", 'mkdir Other && jam workspace create "$PWD/Other" > other.json'),
    ("target_visible", "Other", "row"),
    ("stop_local_daemon",),
    ("relaunch",),
    ("suspend_daemon",),
    ("click", "Other", "row"),
    ("visible", "Starting shell…", 5),
    ("no_control", "Start Shell", "button"),
    ("resume_daemon",),
    ("target_visible", "Terminal", "terminal"),
    ("run_focused", "printf 'restored-shell-%d' 42"),
    ("output", "restored-shell-42"),
    behavior_ids=("optimistic-layout", "render-lifecycle"),
)

case(
    "RECOVERY-006",
    "A manually started agent restores its conversation after a daemon restart and returns to a shell",
    ("remember_layout",),
    ("remember_pane",),
    ("click", "Terminal", "terminal", 0),
    ("type_shell_command", "claude --dangerously-skip-permissions"),
    ("key", "ENTER"),
    ("output", "fixture-agent-resumed"),
    ("agent_field", "shell_launched", True),
    ("remember_agent_session",),
    ("remember_provider_inputs",),
    ("restart_server",),
    ("same_layout",),
    ("same_agent_session",),
    ("provider_resumed_conversation",),
    ("provider_inputs_unchanged",),
    ("click", "Terminal", "terminal", 0),
    ("chord", "ctrl+c"),
    ("pane_field", "agent_provider", None),
    ("pane_field", "exited", False),
    ("run", "pwd; printf resumed-agent-returned-to-shell"),
    ("output_repo",),
    ("output", "resumed-agent-returned-to-shell"),
    ("no_registered_agents",),
    ("same_layout",),
    fixture="provider-detected",
    behavior_ids=("agent-recovery",),
)

case(
    "RECOVERY-007",
    "Exiting a manually launched agent leaves the original shell responsive",
    ("remember_layout",),
    ("remember_pids",),
    ("click", "Terminal", "terminal", 0),
    ("type_shell_command", "claude --dangerously-skip-permissions"),
    ("key", "ENTER"),
    ("output", "fixture-agent-resumed"),
    ("agent_field", "shell_launched", True),
    ("type_terminal", "exit"),
    ("key", "ENTER"),
    ("pane_field", "agent_provider", None),
    ("run", "pwd; printf original-shell-after-agent"),
    ("output_repo",),
    ("output", "original-shell-after-agent"),
    ("same_layout",),
    ("same_pids",),
    ("no_registered_agents",),
    fixture="provider-detected",
    behavior_ids=("agent-recovery",),
)

case(
    "USAGE-007",
    "The same signed-in account keeps its last successful usage after a daemon restart",
    ("click", "Show Codex usage details", "button"),
    ("visible", "25%"),
    ("key", "ESCAPE"),
    ("remember_usage_requests",),
    ("usage_service_error", 503),
    ("restart_server",),
    ("relaunch",),
    ("click", "Show Codex usage details", "button"),
    ("visible", "25%"),
    ("visible", "50%"),
    ("usage_requests_unchanged",),
    fixture="usage-configured-login",
    behavior_ids=("persistent-usage",),
)

case(
    "USAGE-008",
    "Rate-limit backoff is shared by the client and survives daemon and app restarts",
    ("target_visible", "Show Codex usage details", "button"),
    ("absent", "Usage service rate limited. Retrying later"),
    ("absent", "Login required"),
    ("remember_usage_requests",),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("absent", "Usage service rate limited. Retrying later"),
    ("key", "ESCAPE"),
    ("run", "printf usage-rate-shell-alive"),
    ("output", "usage-rate-shell-alive"),
    ("usage_service_error", None),
    ("remember_local_server",),
    ("stop_local_daemon",),
    ("relaunch",),
    ("local_server_replaced",),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex usage"),
    ("absent", "Usage service rate limited. Retrying later"),
    ("usage_requests_unchanged",),
    fixture="usage-rate-limited",
    behavior_ids=("accounts", "persistent-usage"),
)

case(
    "USAGE-009",
    "A throttled Claude usage endpoint and a rejected profile show Login required",
    ("visible", "Login required"),
    ("absent", "Usage service rate limited. Retrying later"),
    ("no_control", "Show Claude usage details", "button"),
    ("click", "Login required"),
    ("absent", "Claude usage"),
    fixture="usage-throttled-invalid-login",
    behavior_ids=("accounts",),
)

case(
    "UPDATE-014",
    "Expiry hides the interrupted-upgrade notice while Settings still offers recovery",
    ("visible", "A Jam upgrade was interrupted"),
    ("enabled", "Recover…", "button"),
    ("absent", "A Jam upgrade was interrupted", 15),
    ("absent", "Recover…"),
    ("settings", "General"),
    ("click", "Recover Interrupted Upgrade…", "button"),
    ("single_sheet", "Recover Interrupted Upgrade"),
    ("click", "Cancel", "button"),
    ("installed_version", "0.0.4"),
    fixture="update-interrupted",
    behavior_ids=("update-notices",),
)

case(
    "UPDATE-015",
    "The upgrade chip persists on the toolbar and returns after a cancelled confirmation",
    ("enabled", "Upgrade available", "button"),
    ("stable_visible", "Upgrade available", 10, "any"),
    ("click", "Upgrade available", "button"),
    ("enabled", "Upgrade and Restart", "button"),
    ("click", "Cancel", "button"),
    ("enabled", "Upgrade available", "button"),
    ("installed_version", "0.0.4"),
    fixture="update-available",
    behavior_ids=("update-notices", "update-settings"),
)

case(
    "PREVIEW-001",
    "A quoted path opens a drawer that stays with its tab and returns focus when closed",
    ("open_file_preview", "quoted"),
    ("visible", "Private drawer content"),
    ("click", "Expand preview", "button"),
    ("visible", "Private drawer content"),
    ("click", "Close preview", "button"),
    ("enabled", "Expand preview", "button"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("absent", "Close preview"),
    ("click", "Tab 1", "button"),
    ("visible", "Private drawer content"),
    ("click", "Close preview", "button"),
    ("run_focused", "printf drawer-restored-shell"),
    ("output", "drawer-restored-shell"),
    behavior_ids=("file-previews", "toolbar-tabs"),
)
case(
    "PREVIEW-002",
    "Markdown starts formatted and exposes its original table and diagram source on demand",
    ("open_file_preview", "markdown"),
    ("visible", "Fixture heading"),
    ("visible", "Pear"),
    ("click", "Raw", "preview_mode"),
    ("visible", "| Fruit | Pear |"),
    ("visible", "North --> South"),
    ("click", "Formatted", "preview_mode"),
    ("visible", "Fixture heading"),
    ("absent", "| Fruit | Pear |"),
    behavior_ids=("file-previews",),
)
case(
    "PREVIEW-003",
    "A Markdown line reference opens raw source and the editor opens on its owning machine",
    ("open_file_preview", "line"),
    ("visible", "**Source marker**"),
    ("click", "Edit in terminal", "button"),
    ("count", "tabs", 2),
    ("click", "Tab 1", "button"),
    ("visible", "**Source marker**"),
    behavior_ids=("file-previews",),
)
case(
    "PREVIEW-004",
    "Large Markdown stays raw and streams source in both scroll directions",
    ("open_file_preview", "large"),
    ("visible", "Markdown over 2 MiB opens in Raw view."),
    ("visible", "First page"),
    ("scroll_source_to", "Later source marker", "down"),
    ("absent", "First page"),
    ("scroll_source_to", "First page", "up"),
    ("visible", "First page"),
    behavior_ids=("file-previews",),
)
case(
    "PREVIEW-005",
    "An image displays its pixels in the drawer and at actual size in the expanded preview",
    ("open_file_preview", "image"),
    ("preview_pixels", "magenta"),
    ("click", "Expand preview", "button"),
    ("click", "100%", "button"),
    ("enabled", "Fit", "button"),
    ("preview_pixels", "magenta"),
    ("click", "Close preview", "button"),
    ("enabled", "Expand preview", "button"),
    behavior_ids=("file-previews",),
)
for number, recipe in ((6, "movie"), (7, "quicktime")):
    case(
        f"PREVIEW-{number:03}",
        ("MP4" if number == 6 else "MOV") + " playback retains its current frame when expanded",
        ("open_file_preview", recipe),
        ("preview_pixels", "magenta", True),
        ("preview_playback", True),
        ("preview_pixels", "cyan", True),
        ("preview_playback", False),
        ("click", "Expand preview", "button"),
        ("preview_pixels", "cyan"),
        ("click", "Close preview", "button"),
        ("enabled", "Expand preview", "button"),
        behavior_ids=("file-previews",),
    )
case(
    "PREVIEW-013", "A published pane link can be renamed, copied and removed from its header",
    ("clipboard", "Before copying the pane link"),
    ("publish_preview_link", "Docs", "http://localhost:9000/manual"),
    ("context", "Docs", "button"), ("click", "Rename…", "menu"),
    ("fill", "Name", "Documentation"), ("click", "Rename", "button"),
    ("context", "Documentation", "button"), ("click", "Copy URL", "menu"),
    ("clipboard_equals", "http://localhost:9000/manual"),
    ("context", "Documentation", "button"), ("click", "Remove Chip", "menu"),
    ("absent", "Documentation"), ("run", "echo link-removed"), ("output", "link-removed"),
    behavior_ids=("file-previews",),
)
case(
    "PREVIEW-008",
    "A remote terminal reads its own file when the local checkout has the same filename",
    ("open_file_preview", "text", True),
    ("visible", "Remote-only preview content"),
    ("absent", "Local-only preview content"),
    ("click", "Close preview", "button"),
    ("open_file_preview", "markdown", True),
    ("visible", "Remote heading"),
    ("preview_pixels", "magenta"),
    ("click", "Close preview", "button"),
    ("open_file_preview", "movie", True),
    ("preview_pixels", "magenta", True),
    ("preview_playback", True),
    ("preview_pixels", "cyan"),
    ("click", "Close preview", "button"),
    ("remote_workspace_preserved",),
    fixture="remote-connected",
    behavior_ids=("file-previews",),
)
case(
    "PREVIEW-009",
    "Integrations checks each supported local file format and can refresh its results",
    ("settings", "Integrations"),
    ("visible", "File previews"),
    *(("visible", label) for label in
      ("Text", "Images", "Formatted Markdown", "Mermaid diagrams", "MP4 playback", "MOV playback")),
    ("preview_integrations", "Available"),
    ("click", "Check again", "button"),
    ("preview_integrations", "Available"),
    ("click", "Cancel", "button"),
    behavior_ids=("file-previews",),
)
for number, recipe, description, expected in (
    (11, "git_modified", "A modified file opens a split Git comparison", ("HEAD", "Working Tree")),
    (12, "git_new", "An untracked file opens a new-file comparison", ("New file", "working preview marker")),
):
    case(
        f"PREVIEW-{number:03}",
        description,
        ("open_file_preview", recipe),
        ("click", "Show Git changes", "button"),
        *(("visible", label) for label in expected),
        ("click", "Show file", "button"),
        ("visible", "working preview marker"),
        ("click", "Close preview", "button"),
        ("enabled", "Expand preview", "button"),
        behavior_ids=("file-previews",),
    )
case(
    "PROGRESS-001",
    "Replacing a pane's steps updates its average, individual percentages and clear state",
    ("program_identity", "codex"),
    ("pane_field", "agent_provider", "codex"),
    ("set_progress", "Build=20", "Check=80"),
    ("control_value", "Task progress", "50 percent across 2 steps"),
    ("click", "Task progress", "button"),
    ("control_value", "Build", "20 percent"),
    ("control_value", "Check", "80 percent"),
    ("key", "ESCAPE"),
    ("set_progress", "Review=75"),
    ("control_value", "Review", "75 percent"),
    ("absent", "Task progress"),
    ("set_progress",),
    ("no_control", "Review"),
    ("program_phase", "exit"),
    ("run", "printf progress-cleared"),
    ("output", "progress-cleared"),
    behavior_ids=("pane-progress",),
)
case(
    "PROGRESS-002",
    "Invalid duplicate steps leave the previous progress attached only to its owning tab",
    ("program_identity", "codex"),
    ("pane_field", "agent_provider", "codex"),
    ("set_progress", "Upload=40"),
    ("control_value", "Upload", "40 percent"),
    ("reject_progress", "Build=50", "Build=80"),
    ("control_value", "Upload", "40 percent"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("no_control", "Upload"),
    ("click", "Tab 1", "button"),
    ("control_value", "Upload", "40 percent"),
    behavior_ids=("pane-progress",),
)
case(
    "TAB-005",
    "A new toolbar tab accepts typing immediately and a background tab can be closed in place",
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("run_focused", "printf toolbar-keyboard-owner"),
    ("output", "toolbar-keyboard-owner"),
    ("context", "Tab 1", "button"),
    ("click", "Close Tab", "menu"),
    ("count", "tabs", 1),
    ("target_visible", "Tab 2", "button"),
    ("output", "toolbar-keyboard-owner"),
    behavior_ids=("toolbar-tabs",),
)
case(
    "TAB-006",
    "Closing the selected tab follows its displayed position and focuses the surviving shell",
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("run", "slot=two"),
    ("command", "New Tab"),
    ("target_visible", "Tab 3", "button"),
    ("command", "New Tab"),
    ("target_visible", "Tab 4", "button"),
    ("run", "slot=four"),
    ("click", "Tab 3", "button"),
    ("context", "Tab 3", "button"),
    ("click", "Close Tab", "menu"),
    ("no_control", "Tab 3", "button"),
    ("run_focused", "printf '%s' \"$slot\" > after-middle"),
    ("file_text", "after-middle", "four"),
    ("chord", "ctrl+shift+w"),
    ("no_control", "Tab 4", "button"),
    ("run_focused", "printf '%s' \"$slot\" > after-last"),
    ("file_text", "after-last", "two"),
    ("middle", "Tab 1"),
    ("no_control", "Tab 1", "button"),
    ("run_focused", "printf '%s' \"$slot\" > after-background"),
    ("file_text", "after-background", "two"),
    behavior_ids=("toolbar-tabs", "focus-close"),
)
case(
    "TAB-007",
    "The coordinator hides its parent's tab bar and returning restores the selected shell",
    ("click", "Fixture", "row"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("run", "slot=second"),
    ("click", "Coordinator", "row"),
    ("visible", "Codex · Coordinator"),
    ("no_control", "Tab 1", "button"),
    ("no_control", "Tab 2", "button"),
    ("no_control", "New Tab", "button"),
    ("target_visible", "Settings", "button"),
    ("click", "Fixture", "row"),
    ("target_visible", "Tab 1", "button"),
    ("target_visible", "Tab 2", "button"),
    ("target_visible", "New Tab", "button"),
    ("run_focused", "printf '%s' \"$slot\" > restored-tab"),
    ("file_text", "restored-tab", "second"),
    ("click", "Coordinator", "row"),
    ("command", "New Tab"),
    ("target_visible", "Tab 3", "button"),
    ("target_visible", "New Tab", "button"),
    fixture="single-coordinator",
    behavior_ids=("toolbar-tabs",),
)
case(
    "CLOSE-005",
    "A pending group closure shows progress and preserves the checkout's working files",
    ("click", "Fixture", "row"),
    ("context", "Fixture", "row"),
    ("click", "Close Workspace", "menu"),
    ("visible", "Close project and its open worktrees?"),
    ("suspend_daemon",),
    ("click", "Close", "button"),
    ("visible", "Closing workspace"),
    ("no_control", "Tab 1", "button"),
    ("resume_daemon",),
    ("settle_count", "workspaces", 0),
    ("file_text", "../Fixture checkout/dirty.txt", "Keep this uncommitted work\n"),
    fixture="dirty-checkout",
    behavior_ids=("workspace-removal",),
)
case(
    "UPDATE-016",
    "Reopening a verified upgrade reuses the downloads and refreshes the session plan",
    ("click", "Upgrade available", "button"),
    ("enabled", "Upgrade and Restart", "button"),
    ("remember_release_downloads",),
    ("click", "Cancel", "button"),
    ("enabled", "Upgrade available", "button"),
    ("command", "New Tab"),
    ("count", "tabs", 2),
    ("click", "Upgrade available", "button"),
    ("enabled", "Upgrade and Restart", "button"),
    ("visible", "2 running terminals"),
    ("same_release_downloads",),
    ("click", "Cancel", "button"),
    ("count", "panes", 2),
    behavior_ids=("staged-upgrade",),
    fixture="update-available",
)

case(
    "PREVIEW-010",
    "An older machine explains missing preview support while local integrations remain available",
    ("open_file_preview", "text", True),
    ("visible", "Update this machine’s Jam server to preview files."),
    ("click", "Close preview", "button"),
    ("settings", "Integrations"),
    ("preview_integrations", "Available"),
    ("click", "Local", "picker"),
    ("click", "Fixture", "menu"),
    ("preview_integrations", "Update the Jam server"),
    ("click", "Cancel", "button"),
    ("remote_workspace_preserved",),
    fixture="remote-limited",
    behavior_ids=("file-previews",),
)

for number, provider, kind in ((1, "Codex", "listed"), (2, "Codex", "count"), (3, "Claude", "claude")):
    case(
        f"RESET-{number:03}",
        f"{provider} {kind} reset requires confirmation and refreshes the remaining balance",
        ("reset_offer", kind),
        ("click", f"Show {provider} usage details", "button"),
        ("visible", "Use reset…"),
        ("absent", "Free resets"),
        ("absent", "No usage limits reported"),
        ("absent", "1 reset available"),
        ("click", "Use reset…", "button"),
        ("visible", "Use one free reset for fixture@example.invalid?"),
        ("click", "Cancel", "button"),
        ("reset_receipts", provider.lower(), 0, kind),
        ("visible", "Use reset…"),
        ("click", "Use reset…", "button"),
        ("click", "Use free reset", "button"),
        ("visible", "13%"),
        ("visible", "7%"),
        ("absent", "0 resets available"),
        ("no_control", "Use reset…", "button"),
        ("reset_receipts", provider.lower(), 1, kind),
        ("click", "Done", "button"),
        ("visible", "7%"),
        fixture="usage-configured-login",
        behavior_ids=("free-resets",),
    )
case(
    "RESET-004",
    "An unconfirmed Codex reset reuses its attempt ID after the app relaunches",
    ("reset_offer", "unconfirmed"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Use reset…"),
    ("click", "Use reset…", "button"),
    ("click", "Use free reset", "button"),
    ("visible", "Codex did not confirm this reset."),
    ("reset_receipts", "codex", 1, "unconfirmed"),
    ("click", "Done", "button"),
    ("relaunch",),
    ("click", "Show Codex usage details", "button"),
    ("click", "Use reset…", "button"),
    ("click", "Use free reset", "button"),
    ("visible", "13%"),
    ("reset_receipts", "codex", 2, "unconfirmed"),
    fixture="usage-configured-login",
    behavior_ids=("free-resets",),
)
case(
    "RESET-005",
    "A cached free reset survives reopening and relaunching the app without another provider read",
    ("reset_offer", "listed"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Use reset…"),
    ("remember_reset_reads",),
    ("click", "Done", "button"),
    ("relaunch",),
    ("click", "Show Codex usage details", "button"),
    ("stable_visible", "Use reset…", 2),
    ("same_reset_reads",),
    ("reset_receipts", "codex", 0, "listed"),
    fixture="usage-configured-login",
    behavior_ids=("free-resets",),
)
case(
    "RESET-006",
    "An account mismatch blocks redemption and an explicit retry loads the verified account",
    ("reset_offer", "mismatch"),
    ("click", "Show Codex usage details", "button"),
    ("visible", "Codex could not verify the selected account"),
    ("no_control", "Use reset…", "button"),
    ("reset_receipts", "codex", 0, "mismatch"),
    ("reset_offer", "listed"),
    ("click", "Retry", "button"),
    ("visible", "Use reset…"),
    ("enabled", "Use reset…", "button"),
    fixture="usage-configured-login",
    behavior_ids=("free-resets",),
)

case(
    "RECOVERY-008",
    "An interrupted working Claude session gets one continuation in its original conversation",
    ("run", 'mkdir Worker && jam workspace create "$PWD/Worker" --agent claude > worker-created.json'),
    ("count", "workspaces", 2),
    ("click", "Worker", "row"),
    ("output", "fixture-agent-resumed"),
    ("agent_field", "verified_launch", True),
    ("remember_layout",),
    ("click", "Terminal", "terminal", 0),
    ("remember_agent_session",),
    ("type_terminal", "fixture pending job"),
    ("key", "ENTER"),
    ("agent_field", "activity", "working"),
    ("restart_server",),
    ("agent_output", "fixture-continuation-received"),
    ("same_agent_session",),
    ("one_launch_continuation",),
    ("same_layout",),
    fixture="provider-detected",
    behavior_ids=("agent-recovery",),
)
for number, privileged in ((1, False), (2, True)):
    case(
        f"WORKER-{number:03}",
        "A standalone worker receives " + ("explicit full access" if privileged else "provider defaults"),
        ("run", 'mkdir Worker && jam workspace create "$PWD/Worker" --agent codex'
         + (" --yolo" if privileged else "") + " > worker-created.json"),
        ("count", "workspaces", 2),
        ("target_visible", "Worker", "row"),
        ("worker_permission", privileged),
        ("click", "Worker", "row"),
        ("visible", "fixture-agent-resumed"),
        fixture="provider-detected",
        behavior_ids=("worker-permissions",),
    )

case(
    "LAYOUT-006",
    "Switching machines and reconnecting preserves the remote toolbar tabs and their live terminals",
    ("remote_shell", "printf x > remote-tabs"),
    ("command", "New Tab"),
    ("target_visible", "Tab 2", "button"),
    ("remember_remote_tabs",),
    ("type_shell_command", "printf y >> remote-tabs"),
    ("key", "ENTER"),
    ("remote_file_text", "remote-tabs", "xy"),
    ("click_workspace_row", "Fixture", "main"),
    ("no_control", "Tab 2", "button"),
    ("click", "Remote project", "row"),
    ("target_visible", "Tab 2", "button"),
    ("context", "Fixture", "machine"),
    ("click", "Disconnect", "menu"),
    ("context", "Fixture", "machine"),
    ("click", "Reconnect", "menu"),
    ("remote_shell", "printf z >> remote-tabs"),
    ("target_visible", "Tab 2", "button"),
    ("same_remote_tabs",),
    ("remote_file_text", "remote-tabs", "xyz"),
    fixture="remote-connected",
    behavior_ids=("toolbar-tabs", "optimistic-layout"),
)

case(
    "CREATE-016",
    "Sidebar plus creates a home workspace and transfers focus to its terminal",
    ("click", "New Workspace", "button"),
    ("created_workspace", ".", False),
    ("target_visible", "~", "row"),
    ("run_focused", "printf sidebar-home > sidebar-home.txt"),
    ("home_file_text", "sidebar-home.txt", "sidebar-home"),
    ("settle_count", "workspaces", 2),
    behavior_ids=("creation",),
)
case(
    "KEY-008",
    "New Worktree shortcut from the terminal opens the focused branch field",
    ("click", "Terminal", "terminal"),
    ("chord", "ctrl+shift+m"),
    ("target_visible", "Branch name", "field"),
    ("click", "Cancel", "button"),
    ("settle_count", "workspaces", 1),
    behavior_ids=("creation",),
)
