import json
import os
import pty
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace

import pytest

from jam_e2e.profile import Profile


def test_native_input_log_does_not_change_workspace_counts(tmp_path):
    from jam_e2e.driver import Desktop

    profile = Profile(tmp_path, Path("/bin/true"), Path("/bin/true"))
    ui = Desktop("macos", None, None, profile)
    ui.native_input_command(["/bin/echo", "layout"])
    assert profile.git("status", "--porcelain") == ""
    assert json.loads((profile.root / "native-input-source.log").read_text())["stdout"] == "layout\n"


def test_fixture_never_reuses_personal_profile(tmp_path, monkeypatch):
    identity = {"CODEX_THREAD_ID", "CODEX_SESSION_ID", "JAM_PANE_ID", "JAM_PANE_GENERATION",
                "JAM_AGENT_ID", "JAM_AGENT_RUN_ID", "JAM_SKILL_PATH", "CLAUDECODE"}
    for key in identity:
        monkeypatch.setenv(key, "personal")
    monkeypatch.setenv("OPENAI_API_KEY", "must-not-inherit")
    monkeypatch.setenv("SSH_AUTH_SOCK", "/personal/agent")
    monkeypatch.setenv("XDG_RUNTIME_DIR", "/isolated-compositor")
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-fixture")
    profile = Profile(tmp_path, Path("/bin/true"), Path("/bin/true"))
    assert identity.isdisjoint(profile.env)
    assert "OPENAI_API_KEY" not in profile.env
    assert "SSH_AUTH_SOCK" not in profile.env
    assert profile.env["HOME"] == str(tmp_path / "home")
    assert profile.env["TMPDIR"] == str(tmp_path / "tmp")
    assert profile.temporary.stat().st_mode & 0o077 == 0
    assert profile.env["WAYLAND_DISPLAY"] == "/isolated-compositor/wayland-fixture"
    assert profile.env["XDG_RUNTIME_DIR"] == str(tmp_path / "run")
    assert profile.git("status", "--porcelain") == ""
    assert profile.socket.parent.stat().st_mode & 0o077 == 0
    assert profile.env["JAM_DEFAULTS_SUITE"].startswith("dev.saffronjam.e2e.")
    if sys.platform == "darwin":
        login_path = subprocess.check_output(
            [profile.env["SHELL"], "-lc", 'printf %s "$PATH"'], env=profile.env, text=True
        )
        assert login_path == profile.env["PATH"]


def test_terminal_probe_observes_real_pty_input(tmp_path):
    from jam_e2e.driver import wait

    master, slave = pty.openpty()
    output = tmp_path / "result.json"
    probe = Path(__file__).parents[1] / "jam_e2e/terminal_probe.py"
    child = subprocess.Popen(
        [sys.executable, str(probe), str(output)], stdin=slave, stdout=slave, stderr=slave
    )
    try:
        wait(lambda: output.with_suffix(".ready").exists(), "raw probe startup")
        assert json.loads(output.with_suffix(".events").read_text())["hex"] == ""
        os.write(master, b"\x01x")
        wait(lambda: json.loads(output.with_suffix(".events").read_text())["hex"] == "0178",
             "live raw PTY observation")
        child.wait(timeout=5)
        assert child.returncode == 0
        assert '"hex": "0178"' in output.read_text()
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        os.close(master)
        os.close(slave)


def test_raw_sequence_spans_separate_gestures_and_rejects_extra_bytes(tmp_path):
    from jam_e2e.driver import wait
    from jam_e2e.steps import execute

    output = tmp_path / "probe.json"
    master, slave = pty.openpty()
    jam = SimpleNamespace(profile=SimpleNamespace(repo=tmp_path), ui=None)
    probe = Path(__file__).parents[1] / "jam_e2e/terminal_probe.py"
    try:
        with subprocess.Popen([sys.executable, str(probe), str(output), "sequence", "5"],
                              stdin=slave, stdout=slave, stderr=slave) as child:
            wait(output.with_suffix(".ready").exists, "raw probe startup", timeout=3)
            os.write(master, b"\x01")
            wait(lambda: json.loads(output.with_suffix(".events").read_text())["hex"] == "01",
                 "first gesture", timeout=2)
            time.sleep(0.7)  # Ordinary single-gesture probes finish on this pause.
            os.write(master, b"x")
            execute(jam, ("finish_probe",), {})
            child.wait(timeout=3)
            assert child.returncode == 0
        execute(jam, ("probe_hex", "0178"), {})
        with pytest.raises(AssertionError, match="Raw PTY input"):
            execute(jam, ("probe_hex", "01"), {})
    finally:
        os.close(master)
        os.close(slave)


def test_worktree_created_at_head_rejects_an_ignored_base(tmp_path):
    from jam_e2e.steps import execute

    profile = Profile(tmp_path, Path(sys.executable), Path(sys.executable))
    jam = SimpleNamespace(profile=profile, ui=None)
    execute(jam, ("git_tag_before_head", "fixture-base"), {})
    branch = "feature/日本語-with-dashes"
    profile.git("branch", branch)
    with pytest.raises(AssertionError, match="expected fixture-base"):
        execute(jam, ("git_branch", branch, "fixture-base"), {})
    profile.git("branch", "-f", branch, "fixture-base")
    execute(jam, ("git_branch", branch, "fixture-base"), {})


def test_json_cli_error_never_counts_as_success(tmp_path, monkeypatch):
    profile = Profile(tmp_path, Path("/bin/true"), Path("/bin/true"))
    monkeypatch.setattr(
        subprocess,
        "run",
        lambda *args, **kwargs: subprocess.CompletedProcess(
            [], 0, stdout='{"Error":"pane is missing"}', stderr=""
        ),
    )
    with pytest.raises(AssertionError, match="pane is missing"):
        profile.call("pane", "send", "--pane", "missing", "--text", "probe")
    event = json.loads((tmp_path / "cli-events.jsonl").read_text())
    assert event["reply"] == {"Error": "pane is missing"}


def test_cleanup_accepts_an_already_reaped_owned_daemon():
    with tempfile.TemporaryDirectory(prefix="jhc-") as directory:
        profile = Profile(Path(directory), Path(sys.executable), Path(sys.executable))
        child = subprocess.Popen([sys.executable, "-c", "pass"])
        child.wait(timeout=5)
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(str(profile.socket))
        (profile.socket.parent / "release.json").write_text(json.dumps({"pid": child.pid}))
        profile.stop()


@pytest.mark.parametrize("belongs", [True, False])
def test_failed_daemon_stop_cleans_only_the_owned_process(monkeypatch, belongs):
    from jam_e2e.driver import wait

    with tempfile.TemporaryDirectory(prefix="jhc-") as directory:
        profile = Profile(Path(directory), Path(sys.executable), Path(sys.executable))
        ready = profile.root / "daemon.ready"
        child = subprocess.Popen(
            [sys.executable, "-c",
             "import sys; from pathlib import Path; Path(sys.argv[1]).touch(); sys.stdin.read()",
             str(ready)],
            env=dict(profile.env, JAM_SOCKET=str(profile.socket if belongs else "/foreign/socket")),
            stdin=subprocess.PIPE,
        )
        try:
            wait(ready.exists, "fixture daemon startup before publishing its PID")
            with socket.socket(socket.AF_UNIX) as listener:
                listener.bind(str(profile.socket))
            (profile.socket.parent / "release.json").write_text(json.dumps({"pid": child.pid}))

            def failed_stop(*args):
                raise RuntimeError("public stop failed")

            monkeypatch.setattr(profile, "call", failed_stop)
            with pytest.raises(RuntimeError, match="public stop failed") as failure:
                profile.stop()
            if belongs:
                child.wait(timeout=5)
                assert child.returncode != 0
                assert json.loads((profile.root / "cleanup.events").read_text())["pid"] == child.pid
            else:
                assert child.poll() is None, "Another profile's process was signalled"
                assert "Refusing to signal" in " ".join(failure.value.__notes__)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=5)
            child.stdin.close()
