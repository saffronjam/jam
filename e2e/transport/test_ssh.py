"""Exercise real OpenSSH and systemd persistence with an owned disposable host."""

import json
import re
import shutil
import subprocess
import tempfile
import uuid
from pathlib import Path

import pytest

from jam_e2e.bundle import prepare
from jam_e2e.driver import wait
from jam_e2e.profile import Profile
from jam_e2e.remote import peer_call


@pytest.fixture
def remote_profile(request):
    cli, daemon, manifest = (
        request.config.getoption(name) for name in ("--cli", "--daemon", "--fixture-bundle")
    )
    assert cli and daemon and manifest, (
        "Supply fixture-configured artifacts and an SSH fixture bundle"
    )
    with tempfile.TemporaryDirectory(prefix="jer-") as directory:
        profile = Profile(Path(directory), Path(cli).resolve(), Path(daemon).resolve())
        resources = None
        try:
            resources = prepare(manifest, request.param, profile)
            yield profile
        finally:
            try:
                profile.stop()
            finally:
                try:
                    if resources:
                        resources.stop()
                finally:
                    output = Path(request.config.getoption("--artifacts-dir")) / request.node.name
                    output.mkdir(parents=True, exist_ok=True)
                    for source in (
                        *profile.root.glob("fixture-*.log"),
                        profile.root / "fixture-ids.json",
                        profile.root / "cli-events.jsonl",
                        profile.state / "jamd.log",
                    ):
                        if source.is_file():
                            shutil.copy2(source, output / source.name)


@pytest.mark.parametrize("remote_profile", ["remote-connected"], indirect=True)
def test_real_ssh_reattaches_the_same_shell(remote_profile):
    profile = remote_profile
    remote = json.loads((profile.root / "fixture-ids.json").read_text())["remote"]
    state = profile.call("--remote", remote, "workspace", "list")["State"]
    pane = state["panes"][0]["id"]
    token = uuid.uuid4().hex

    def run(label, command):
        profile.call("--remote", remote, "pane", "send", "--pane", pane, "--text", command, "--enter")

        def result():
            captured = profile.call("--remote", remote, "pane", "capture", "--pane", pane)["Capture"]
            return re.search(rf"^{label}:(\d+):{token}\s*$", captured, re.MULTILINE)

        return wait(result, f"remote shell produced {label}").group(1)

    # Each CLI invocation tears down its SSH tunnel. The second command must
    # run in the original shell to read the unexported variable set by the first.
    original = run("FIRST", f"jam_test_token={token}; printf '\\nFIRST:%s:%s\\n' \"$$\" \"$jam_test_token\"")
    assert run("REATTACHED", "printf '\\nREATTACHED:%s:%s\\n' \"$$\" \"$jam_test_token\"") == original
    assert linger(profile) == "yes"


def linger(profile):
    return subprocess.run(
        [
            "/usr/bin/ssh",
            "-F",
            str(profile.home / ".ssh/config"),
            "-oBatchMode=yes",
            "jam-fixture",
            "loginctl show-user fixture -p Linger --value",
        ],
        env=profile.env,
        check=True,
        text=True,
        capture_output=True,
        timeout=15,
    ).stdout.strip()


@pytest.mark.parametrize("remote_profile", ["remote-offline"], indirect=True)
def test_offline_remote_rejects_workspace_access(remote_profile):
    profile = remote_profile
    remote = json.loads((profile.root / "fixture-ids.json").read_text())["remote"]
    with pytest.raises(subprocess.CalledProcessError) as unavailable:
        profile.call("--remote", remote, "workspace", "list")
    assert "ssh" in unavailable.value.stderr.lower()


@pytest.mark.parametrize(
    "remote_profile,error",
    [
        ("remote-auth-rejected", "Permission denied"),
        ("remote-password-required", "Permission denied"),
        ("remote-host-untrusted", "Host key verification failed"),
    ],
    indirect=["remote_profile"],
)
def test_real_ssh_authentication_failures_can_be_repaired(remote_profile, error):
    profile = remote_profile
    remote = json.loads((profile.root / "fixture-ids.json").read_text())["remote"]
    with pytest.raises(subprocess.CalledProcessError) as rejected:
        profile.call("--remote", remote, "workspace", "list")
    assert error in rejected.value.stderr
    blocked = {name: (profile.home / ".ssh" / name).read_bytes()
               for name in ("config", "known_hosts")}
    ids = json.loads((profile.root / "fixture-ids.json").read_text())
    info = peer_call(profile, "daemon", "info")["HostInfo"]
    assert (info["build"], info["incarnation"]) == (ids["remote_build"], ids["remote_incarnation"])
    assert [w["id"] for w in peer_call(profile, "workspace", "list")["State"]["workspaces"]] == [ids["remote_workspace"]]
    assert all((profile.home / ".ssh" / name).read_bytes() == value for name, value in blocked.items())
    # Restore the known-good private dependency settings. This repairs the
    # external login, without accepting a key obtained through network scanning.
    for filename in ("config", "known_hosts"):
        shutil.copyfile(
            profile.root / ("ssh-healthy." + filename), profile.home / ".ssh" / filename
        )
    expected = json.loads((profile.root / "fixture-ids.json").read_text())["remote_workspace"]
    state = profile.call("--remote", remote, "workspace", "list")["State"]
    assert [workspace["id"] for workspace in state["workspaces"]] == [expected]


@pytest.mark.parametrize("remote_profile", ["remote-update-available"], indirect=True)
def test_real_remote_update_defers_while_a_shell_is_running(remote_profile, request):
    profile = remote_profile
    ids = json.loads((profile.root / "fixture-ids.json").read_text())
    bundle = Path(request.config.getoption("--fixture-bundle")).resolve().parent
    builds = json.loads((bundle / "remote/builds.json").read_text())
    old = profile.call("--remote", ids["remote"], "daemon", "info")["HostInfo"]
    assert old["build"] == builds["previous"] != builds["current"]
    with pytest.raises(subprocess.CalledProcessError) as deferred:
        profile.call("remote", "install", ids["remote"], str(bundle / "remote/server.tar.gz"))
    assert "Running sessions prevent the server update" in deferred.value.stderr
    current = profile.call("--remote", ids["remote"], "daemon", "info")["HostInfo"]
    assert current["build"] == old["build"] and current["incarnation"] == old["incarnation"]
    state = profile.call("--remote", ids["remote"], "workspace", "list")["State"]
    assert [workspace["id"] for workspace in state["workspaces"]] == [ids["remote_workspace"]]


@pytest.mark.parametrize("remote_profile", ["remote-incompatible"], indirect=True)
def test_real_incompatible_protocol_is_rejected_without_restarting_the_server(remote_profile, request):
    profile = remote_profile
    ids = json.loads((profile.root / "fixture-ids.json").read_text())
    bundle = Path(request.config.getoption("--fixture-bundle")).resolve().parent
    builds = json.loads((bundle / "remote/builds.json").read_text())
    before = peer_call(profile, "daemon", "info")["HostInfo"]
    assert before["build"] == builds["incompatible"] != builds["current"]
    with pytest.raises(subprocess.CalledProcessError) as rejected:
        profile.call("--remote", ids["remote"], "workspace", "list")
    assert "incompatible jam daemon" in rejected.value.stderr.lower()
    after = peer_call(profile, "daemon", "info")["HostInfo"]
    assert (after["build"], after["incarnation"]) == (before["build"], before["incarnation"])
    state = peer_call(profile, "workspace", "list")["State"]
    assert [workspace["id"] for workspace in state["workspaces"]] == [ids["remote_workspace"]]
    assert {pane["id"]: pane["session_generation"] for pane in state["panes"]} == ids["remote_sessions"]
