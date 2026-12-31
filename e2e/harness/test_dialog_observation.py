"""A native alert's first animation frame must not freeze the OCR crop."""

import io
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

import pytest
from PIL import Image

from jam_e2e import dialogs
from jam_e2e.driver import Desktop
from jam_e2e.steps import execute


def observe_two_frames(check, description):
    for _ in range(2):
        value = check()
        if value:
            return value
    raise AssertionError(description)


def test_sheet_count_uses_dialog_ownership(tmp_path):
    ui = Desktop("linux", "unused", Mock(), SimpleNamespace(repo=tmp_path))
    upgrade = '<dialog name="Upgrade finished"><label name="Upgrade finished"/></dialog>'
    ui.tree = lambda: '<dialog name="Settings">' + upgrade + '</dialog>'
    ui.expect_single_sheet("Upgrade finished")
    ui.tree = lambda: '<frame>' + upgrade + upgrade + '</frame>'
    with pytest.raises(AssertionError, match="Duplicate sheet"):
        ui.expect_single_sheet("Upgrade finished")


@pytest.mark.parametrize("platform, sheet", [
    ("macos", '<AXSheet><AXStaticText value="Local server" width="79" height="16"/></AXSheet>'),
    ("linux", '<dialog><label name="Server — Local" states="showing"/></dialog>'),
])
def test_server_details_requires_the_platform_heading(platform, sheet, monkeypatch):
    ui = Desktop(platform, None, None, None)
    ui.session = Mock(page_source=sheet)
    jam = SimpleNamespace(ui=ui, profile=None)
    monkeypatch.setattr("jam_e2e.driver.wait", observe_two_frames)
    execute(jam, ("server_details", "visible", "Local"), {})
    ui.session.page_source = sheet.replace("Local server", "Local server is not responding.").replace(
        "Server — Local", "Local server is not responding.")
    with pytest.raises(AssertionError, match="one native sheet"):
        execute(jam, ("server_details", "visible", "Local"), {})


def test_native_dialog_title_follows_the_owned_window_as_it_expands(tmp_path, monkeypatch):
    physical = tmp_path / "private"
    physical.mkdir()
    temporary_alias = tmp_path / "temporary"
    temporary_alias.symlink_to(physical, target_is_directory=True)
    ui = Desktop("macos", "unused", Mock(), SimpleNamespace(repo=temporary_alias))
    ui.session = Mock()
    png = io.BytesIO()
    Image.new("RGB", (1024, 768), "white").save(png, format="PNG")
    ui.session.get_screenshot_as_png.return_value = png.getvalue()
    ui.session.displays.return_value = {
        "display": {"rect": {"x": 0, "y": 0, "width": 1024, "height": 768}},
    }
    tiny = {"pid": 456, "rect": {"x": 502, "y": 251, "width": 20, "height": 12}}
    full = {"pid": 456, "rect": {"x": 326, "y": 135, "width": 372, "height": 244}}
    ui.dialog_window = Mock(side_effect=[tiny, tiny, full])
    ui.application_pids = Mock(return_value={123, 456})
    monkeypatch.setattr(dialogs, "wait", observe_two_frames)
    monkeypatch.setattr(dialogs.shutil, "which", lambda name: "/fixture/tesseract")

    def ocr(command, **kwargs):
        assert Path(command[1]).parent == physical.resolve()
        with Image.open(command[1]) as image:
            expanded = image.size == (744, 488)
        header = "level\tblock_num\tpar_num\tline_num\tleft\ttop\twidth\theight\ttext\n"
        words = ("5\t1\t1\t1\t40\t40\t25\t12\tSSH\n"
                 "5\t1\t1\t1\t70\t40\t100\t12\tAuthentication\n") if expanded else ""
        return SimpleNamespace(stdout=header + words)

    monkeypatch.setattr(dialogs.subprocess, "run", ocr)
    ui.dialog("SSH Authentication")

    assert ui.dialog_pid == 456 and ui.dialog_primary == {123}
    assert ui.session.get_screenshot_as_png.call_count == 2
    assert ui.dialog_window.call_count == 3
    with Image.open(physical / "dialog-window.png") as crop:
        assert crop.size == (372, 244)
    ui.session.execute.assert_not_called()  # Observation never repeats an input action.


def test_native_dialog_observation_rejects_a_replacement_prompt(tmp_path, monkeypatch):
    ui = Desktop("macos", "unused", Mock(), SimpleNamespace(repo=tmp_path))
    ui.session = Mock()
    bounds = {"x": 326, "y": 135, "width": 372, "height": 244}
    ui.dialog_window = Mock(side_effect=[
        {"pid": 456, "rect": bounds}, {"pid": 789, "rect": bounds},
    ])
    monkeypatch.setattr(dialogs.shutil, "which", lambda name: "/fixture/tesseract")
    with pytest.raises(AssertionError, match="prompt changed while observing"):
        ui.dialog("SSH Authentication")
    ui.session.get_screenshot_as_png.assert_not_called()
    ui.session.execute.assert_not_called()


@pytest.mark.parametrize("title", ["Cancel", "Trust Host", "Continue"])
def test_prompt_action_clicks_the_named_button_in_the_owned_window(tmp_path, title, monkeypatch):
    monkeypatch.setattr(dialogs, "observer", lambda path: str(path.with_suffix("")))
    ui = Desktop("macos", "unused", tmp_path / "Jam.app", SimpleNamespace(repo=tmp_path))
    ui.dialog_active, ui.dialog_pid = True, 456
    ui.application_pids = Mock(return_value={123})
    ui._actions = Mock()
    ui.session = Mock()
    png = io.BytesIO()
    Image.new("RGB", (1024, 768), "white").save(png, format="PNG")
    ui.session.get_screenshot_as_png.return_value = png.getvalue()
    ui.session.displays.return_value = {
        "display": {"rect": {"x": 0, "y": 0, "width": 1024, "height": 768}},
    }
    ui.dialog_window = Mock(return_value={
        "pid": 456, "rect": {"x": 500, "y": 200, "width": 200, "height": 100},
    })
    ui.native_input_command = Mock(return_value=SimpleNamespace(
        stdout='[{"x":0.15,"y":0.81,"width":0.25,"height":0.18}]'))
    ui.dialog_button(title)
    assert ui.native_input_command.call_args.args[0][-2:] == [str(tmp_path / "dialog-button-window.png"), title]
    with Image.open(tmp_path / "dialog-button-window.png") as crop:
        assert crop.size == (200, 100)
    ui.session.click.assert_called_once_with(555, 290)
