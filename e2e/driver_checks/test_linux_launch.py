"""Observe process ownership at the native GTK driver's AT-SPI boundary."""

import json
import os
import time
from pathlib import Path
from types import SimpleNamespace
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import pytest
from selenium.common.exceptions import SessionNotCreatedException

from jam_e2e.driver import Desktop


@pytest.mark.parametrize(("exit_command", "outcome"), (
    ("exit 37", "exit code 37"),
    ("kill -TERM $$", "signal SIGTERM (15)"),
))
def test_early_native_exit(request, tmp_path, exit_command, outcome):
    launcher = tmp_path / "exit-before-registration"
    launcher.write_text(
        '#!/bin/sh\nprintf "%s\\n" "$$" >> "$HOME/launches"\n'
        'echo "native startup diagnostic" >&2\n' + exit_command + '\n'
    )
    launcher.chmod(0o700)
    profile = SimpleNamespace(root=tmp_path, repo=tmp_path, env=dict(os.environ, HOME=str(tmp_path)))
    ui = Desktop("linux", request.config.getoption("--webdriver-url"), launcher, profile)

    start = time.monotonic()
    with pytest.raises(SessionNotCreatedException) as error:
        ui.launch()
    elapsed = time.monotonic() - start
    pid, = map(int, (tmp_path / "launches").read_text().splitlines())
    assert f"PID {pid}" in error.value.msg and outcome in error.value.msg, error.value.msg
    assert "native startup diagnostic" in error.value.msg
    assert elapsed < 15, f"Native exit took {elapsed:.1f}s to report"
    assert not Path(f"/proc/{pid}").exists(), "The launching driver must reap its child"
    receipts = Path(os.environ["APPIUM_ARTIFACT_OUTPUT_PATH"]).glob(f"native-launch-{pid}-*.json")
    receipt, = (json.loads(path.read_text()) for path in receipts)
    assert receipt["pid"] == pid and receipt["outcome"] == outcome
    assert "memory.events" in receipt["cgroup_before"] and "memory.events" in receipt["cgroup_after"]
    assert "native startup diagnostic" in receipt["webdriver_stderr"]


def test_live_process_missing_from_atspi(request, tmp_path):
    launcher = tmp_path / "live-without-a-window"
    launcher.write_text('#!/bin/sh\necho "$$" > "$HOME/launch-pid"\nexec /usr/bin/sleep 120\n')
    launcher.chmod(0o700)
    caps = {"appium:app": str(launcher), "appium:environ": {"HOME": str(tmp_path)},
            "timeouts": {"implicit": 500}}
    session = Request(request.config.getoption("--webdriver-url").rstrip("/") + "/session",
                      data=json.dumps({"capabilities": {"alwaysMatch": caps}}).encode(),
                      headers={"Content-Type": "application/json"})
    with pytest.raises(HTTPError) as error:
        urlopen(session, timeout=15)
    assert error.value.code == 500
    message = json.load(error.value)["value"]["message"]
    pid = int((tmp_path / "launch-pid").read_text())
    assert f"PID {pid}" in message and "still running at the registration deadline" in message
    assert not Path(f"/proc/{pid}").exists(), "A failed session must clean up its own live child"


def test_pid_attachment_keeps_the_owning_native_session(request, tmp_path):
    probe = Path(__file__).with_name("gtk_probe.py")
    launcher = tmp_path / "gtk-probe"
    launcher.write_text(f'#!/bin/sh\nexec /usr/bin/python3 "{probe}"\n')
    launcher.chmod(0o700)
    profile = SimpleNamespace(root=tmp_path, repo=tmp_path, env=dict(os.environ))
    endpoint = request.config.getoption("--webdriver-url")
    owner = Desktop("linux", endpoint, launcher, profile)
    observer = Desktop("linux", endpoint, launcher, profile)
    owner.launch()
    try:
        pid = owner.client_pid()
        observer.launch(linux_pid=pid)
        try:
            assert observer.client_pid() == pid
            assert observer.element("Increment", "button").is_enabled()
        finally:
            observer.session.quit()
        assert owner.element("Increment", "button").is_enabled()
    finally:
        owner.session.quit()
    assert not Path(f"/proc/{pid}").exists(), "Ending the owning session must reap the launched GTK app"
