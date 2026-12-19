"""Check the independent observer's effective OpenSSH policy without a server."""

import json
import os
import shlex
import subprocess
from types import SimpleNamespace
from unittest.mock import Mock

import pytest

from jam_e2e import remote


@pytest.mark.parametrize("healthy", [False, True])
def test_observer_does_not_inherit_boot_poll_limits(tmp_path, monkeypatch, healthy):
    home = tmp_path / "home"
    ssh = home / ".ssh"
    ssh.mkdir(parents=True)
    config = ssh / "config"
    config.write_text(
        "Host jam-fixture\n  HostName 127.0.0.1\n  User fixture\n"
        "  ConnectTimeout 3\n  ConnectionAttempts 4\n"
        "  StrictHostKeyChecking yes\n  IdentitiesOnly yes\n"
    )
    (ssh / "known_hosts").touch()
    if healthy:
        (tmp_path / "ssh-healthy.config").write_text(config.read_text())
        (tmp_path / "ssh-healthy.known_hosts").touch()
        config.write_text("Host jam-fixture\n  HostName rejected.invalid\n")
    profile = SimpleNamespace(root=tmp_path, home=home, env=os.environ.copy())
    run = subprocess.run
    calls = []

    def inspect(argv, **kwargs):
        calls.append(kwargs)
        # OpenSSH itself resolves command-line/config precedence. -G prints
        # the effective policy without connecting or executing the command.
        return run([argv[0], "-G", *argv[1:]], **kwargs)

    monkeypatch.setattr(remote.subprocess, "run", inspect)
    effective = dict(line.split(None, 1) for line in remote.peer_command(
        profile, "printf observer-marker",
    ).splitlines())
    assert effective["connecttimeout"] == "10"
    assert effective["connectionattempts"] == "1"
    assert effective["hostname"] == "127.0.0.1"
    assert effective["stricthostkeychecking"] in {"true", "yes"}
    assert effective["controlmaster"] == "auto"
    assert effective["controlpath"] == str(tmp_path / "observer.sock")
    assert "ControlMaster" not in config.read_text()
    assert effective["batchmode"] in {"true", "yes"}
    assert effective["identitiesonly"] in {"true", "yes"}
    assert len(calls) == 1 and calls[0]["timeout"] == 20


def test_observer_ssh_failure_is_retained_without_retry(tmp_path, monkeypatch):
    profile = SimpleNamespace(root=tmp_path, home=tmp_path / "home", env={})
    failure = subprocess.CalledProcessError(
        255, ["ssh"], stderr="Connection timed out during banner exchange",
    )
    calls = []

    def reject(*args, **kwargs):
        calls.append((args, kwargs))
        raise failure

    monkeypatch.setattr(remote.subprocess, "run", reject)
    with pytest.raises(subprocess.CalledProcessError) as raised:
        remote.peer_command(profile, "printf observer-marker")
    assert raised.value is failure and len(calls) == 1
    assert (tmp_path / "fixture-ssh-observer.log").read_text() == failure.stderr + "\n"


@pytest.mark.parametrize("query", [("workspace", "list"), ("daemon", "info")])
def test_peer_observation_survives_busy_legacy_socket(monkeypatch, query):
    busy = subprocess.CalledProcessError(
        1, "ssh", stderr="Error: Resource temporarily unavailable (os error 11)\n")
    read = Mock(side_effect=[busy, busy, '{"answer": 123}'])
    monkeypatch.setattr(remote, "peer_command", read)
    assert remote.peer_call(None, *query) == {"answer": 123}
    assert read.call_args_list == [read.call_args] * 3


@pytest.mark.parametrize(("query", "status", "reason", "attempts"), [
    (("workspace", "list"), 1, "Resource temporarily unavailable (os error 11)", 3),
    (("workspace", "list"), 255, "Resource temporarily unavailable (os error 11)", 1),
    (("daemon", "info"), 1, "Permission denied", 1),
    (("daemon", "stop"), 1, "Resource temporarily unavailable (os error 11)", 1),
])
def test_peer_errors_still_fail(monkeypatch, query, status, reason, attempts):
    error = subprocess.CalledProcessError(status, "ssh", stderr=f"Error: {reason}\n")
    read = Mock(side_effect=error)
    monkeypatch.setattr(remote, "peer_command", read)
    with pytest.raises(subprocess.CalledProcessError) as failure:
        remote.peer_call(None, *query)
    assert failure.value is error
    assert read.call_count == attempts


def test_last_shell_exit_requires_the_original_pane_to_exit(tmp_path, monkeypatch):
    profile = SimpleNamespace(root=tmp_path)
    (tmp_path / "fixture-ids.json").write_text(json.dumps({"remote_sessions": {"original": "gen"}}))
    snapshots = iter((
        [],
        [{"id": "different", "exited": True}],
        [{"id": "original", "exited": False}],
        [{"id": "original", "exited": True}],
    ))
    monkeypatch.setattr(remote, "peer_call", lambda *_: {"State": {"panes": next(snapshots)}})

    def observe(check, description):
        assert [check() for _ in range(4)] == [False, False, False, True]

    monkeypatch.setattr(remote, "wait", observe)
    remote.wait_for_exited_sessions(profile)


def test_upgrade_waits_for_matching_committed_transaction_before_querying_daemon(tmp_path, monkeypatch):
    profile = SimpleNamespace(root=tmp_path, env={"JAM_E2E_REMOTE_ARCHIVE": str(tmp_path / "current")})
    (tmp_path / "fixture-ids.json").write_text(json.dumps({
        "remote_build": "old", "remote_incarnation": "before", "remote_workspace": "w",
        "remote_tabs": ["tab"], "remote_sessions": {"pane": "stopped"},
    }))
    (tmp_path / "builds.json").write_text(json.dumps({
        "current": "updated", "archives": {"current": {"build": "package"}},
    }))
    events = []

    def installation(*args):
        events.append(args[1:])

    def cli(_, *command):
        assert events == [("package", "committed")]
        if command == ("daemon", "info"):
            return {"HostInfo": {"incarnation": "after", "build": "updated"}}
        if command == ("workspace", "list"):
            return {"State": {"workspaces": [{"id": "w", "tabs": [{"id": "tab"}]}],
                              "panes": [{"id": "pane", "session_generation": "live", "exited": False}]}}
        assert command == ("pane", "capture", "--pane", "pane")
        return {"Capture": "fixture $ "}

    monkeypatch.setattr(remote, "wait_for_transaction", installation)
    monkeypatch.setattr(remote, "peer_call", cli)
    remote.server_changed(profile, "update")


def test_transaction_observer_checks_build_and_final_phase(tmp_path, monkeypatch):
    folder = tmp_path / ".local/share/jam/servers/transactions"
    folder.mkdir(parents=True)
    for build, phase in [("prior", "committed"), ("candidate", "rolled_back")]:
        (folder / f"{build}.json").write_text(json.dumps({"new_build": build, "phase": phase}))

    def in_guest(_, command, *, timeout):
        return subprocess.check_output(shlex.split(command), text=True, timeout=3,
                                       env={**os.environ, "HOME": str(tmp_path)})

    monkeypatch.setattr(remote, "peer_command", in_guest)
    assert len(remote.server_transactions(None)) == 2
    receipt = remote.wait_for_transaction(None, "candidate", "rolled_back")
    assert receipt["new_build"] == "candidate"
    with pytest.raises(AssertionError, match="rolled_back"):
        remote.wait_for_transaction(None, "candidate", "committed")
