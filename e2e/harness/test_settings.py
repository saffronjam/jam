import json
from types import SimpleNamespace

import pytest

from jam_e2e import screens, steps
from jam_e2e.cases import CASES, DEFAULTS
from jam_e2e.driver import wait
from jam_e2e.steps import execute


@pytest.mark.parametrize("key,incorrect", [
    ("worktrees_directory", "~/wrong"),
    ("copy_on_select", False),
    ("html_preview_javascript", True),
    ("automatic_check_updates", False),
    ("enabled_agents", ["claude"]),
    ("agent_models", {"codex": {}}),
    ("max_agents_per_coordinator", 4),
    ("resume_interrupted_work", False),
    ("appearance", "light"),
    ("close_empty_workspaces", True),
    ("close_empty_tabs", False),
    ("allow_workspace_deletion", False),
])
def test_fresh_profile_journey_detects_each_incorrect_field(tmp_path, monkeypatch, key, incorrect):
    profile = SimpleNamespace(config=tmp_path / "config.toml")
    jam = screens.Jam(None, profile)
    journey = next(case for case in CASES if case.id == "DEFAULT-001")
    checks = [step for step in journey.steps if step[0] == "config"]
    monkeypatch.setattr(screens, "wait", lambda check, label: wait(check, label, timeout=0))

    def write_settings(values):
        # The model map is the only table. The other defaults are TOML scalars or string arrays.
        lines = [
            f"{name} = {json.dumps(value)}" for name, value in values.items() if name != "agent_models"
        ]
        lines.append("[agent_models]")
        lines.extend(f"[agent_models.{provider}]" for provider in values["agent_models"])
        profile.config.write_text("\n".join(lines))

    write_settings(DEFAULTS)
    for step in checks:
        execute(jam, step, {})

    write_settings({**DEFAULTS, key: incorrect})
    with pytest.raises(AssertionError, match=f"persisted {key}="):
        for step in checks:
            execute(jam, step, {})


def test_shortcuts_detect_a_second_right_split_with_the_correct_pane_count(monkeypatch):
    leaf = {"Leaf": "first"}
    second_split = {"vertical": True, "a": {"Leaf": "second"}, "b": {"Leaf": "third"}}
    root = {"Split": {"vertical": False, "a": leaf, "b": {"Split": second_split}}}
    state = {"workspaces": [{"tabs": [{"name": "Tab 2", "root": root}]}]}
    jam = screens.Jam(None, SimpleNamespace(layout=lambda: state))
    monkeypatch.setattr(steps, "wait", lambda check, label: wait(check, label, timeout=0))
    assertion = ("tab_split_directions", "Tab 2", ["right", "down"])
    execute(jam, assertion, {})
    second_split["vertical"] = False
    with pytest.raises(AssertionError, match="Tab 2 splits"):
        execute(jam, assertion, {})
