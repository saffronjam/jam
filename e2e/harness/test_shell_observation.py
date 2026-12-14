"""Regressions from real macOS terminal captures, without altering their text."""

import subprocess
from unittest.mock import Mock

import pytest

from jam_e2e.screens import Jam
from jam_e2e.steps import execute


def test_working_directory_observation_handles_symlinks_and_soft_wraps(tmp_path):
    physical = tmp_path / "physical" / "Project ü with spaces"
    physical.mkdir(parents=True)
    alias = tmp_path / "alias"
    alias.symlink_to(physical.parent, target_is_directory=True)
    jam = Mock()
    jam.profile.repo = alias / physical.name
    jam.profile.layout.return_value = {"panes": [{"id": "pane"}]}
    path = str(physical)
    jam.profile.capture.return_value = "$ " + path[:70] + "\n" + path[70:] + "\n$ "
    execute(jam, ("output_repo",), {})


@pytest.mark.parametrize("actual", ["other", "Project ü withspaces"])
def test_wrong_working_directory_still_fails(tmp_path, monkeypatch, actual):
    from jam_e2e import steps
    from jam_e2e.driver import wait

    monkeypatch.setattr(steps, "wait", lambda check, description: wait(check, description, timeout=0))
    jam = Mock()
    jam.profile.repo = tmp_path / "Project ü with spaces"
    jam.profile.layout.return_value = {"panes": [{"id": "pane"}]}
    jam.profile.capture.return_value = str(tmp_path / actual)
    with pytest.raises(AssertionError, match="terminal output_repo"):
        execute(jam, ("output_repo",), {})


def test_initial_shell_accepts_focus_only_after_its_prompt_arrives(monkeypatch):
    profile, ui = Mock(), Mock()
    profile.socket.is_socket.return_value = False
    profile.layout.return_value = {"workspaces": [{}], "panes": [{"id": "p", "exited": False}]}
    profile.capture.side_effect = ["\r\n ", "$ "]

    def observe(check, description):
        assert not check()
        ui.click.assert_not_called()
        if not profile.socket.is_socket.return_value:
            profile.layout.assert_not_called()
            profile.socket.is_socket.return_value = True
        assert check()

    monkeypatch.setattr("jam_e2e.screens.wait", observe)
    Jam(ui, profile).focus_initial_shell()
    ui.click.assert_called_once_with("Terminal", "terminal", index=0)
    ui.type_shell_command.assert_not_called()


def test_initial_shell_reports_cli_failure_after_socket_publication():
    profile, ui = Mock(), Mock()
    profile.socket.is_socket.return_value = True
    failure = subprocess.CalledProcessError(1, ["jam", "--json", "workspace", "list"])
    profile.layout.side_effect = failure

    with pytest.raises(subprocess.CalledProcessError) as error:
        Jam(ui, profile).focus_initial_shell()

    assert error.value is failure
    profile.layout.assert_called_once_with()
    ui.click.assert_not_called()


def test_narrow_remote_terminal_requires_wrapped_result_not_typed_command():
    from jam_e2e.screens import _has_result

    marker = "REMOTE_UI_706abc9bcd3b4ac39cc7dd13c6d5650f"
    typed = "$ echo; ech\no REMOTE_UI_70'6abc9bcd3b4ac39cc7dd13c6d\n5650f'\n"
    assert not _has_result(typed, marker)
    assert _has_result(typed + marker[:40] + "\n" + marker[40:] + "\n$ ", marker)
