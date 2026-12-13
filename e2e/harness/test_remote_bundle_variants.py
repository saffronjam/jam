import io
import json
import tarfile

import pytest

from fixtures.build_bundle import build, recipes
from fixtures.ssh_service import engine_environment


def test_podman_runs_with_the_machine_owners_xdg_environment(monkeypatch):
    monkeypatch.setenv("HOME", "/machine-owner")
    monkeypatch.setenv("XDG_CONFIG_HOME", "/machine-owner/config")
    monkeypatch.delenv("XDG_RUNTIME_DIR", raising=False)
    spec = recipes(ssh_image="fixture", engine="/bin/podman")["recipes"]["remote-connected"]
    monkeypatch.setenv("JAM_E2E_ENGINE_ENV", spec["environment"]["JAM_E2E_ENGINE_ENV"])
    monkeypatch.setenv("HOME", "/fixture/home")
    monkeypatch.setenv("XDG_CONFIG_HOME", "/fixture/config")
    monkeypatch.setenv("XDG_RUNTIME_DIR", "/fixture/run")
    engine = engine_environment()
    assert engine["HOME"] == "/machine-owner"
    assert engine["XDG_CONFIG_HOME"] == "/machine-owner/config"
    assert "XDG_RUNTIME_DIR" not in engine


def archive(path, role, version, protocol):
    payload = json.dumps(dict(arch="aarch64", server_build=role, release_version=version,
                              protocol=protocol)).encode()
    with tarfile.open(path, "w:gz") as out:
        entry = tarfile.TarInfo("manifest.json")
        entry.size = len(payload)
        out.addfile(entry, io.BytesIO(payload))
    return path


def test_remote_bundle_routes_compatible_update_and_legacy_takeover_separately(tmp_path):
    trust = tmp_path / "trust"
    trust.mkdir()
    current = archive(tmp_path / "current.tar.gz", "current", "0.0.4", "jam/8:test")
    legacy = archive(tmp_path / "legacy.tar.gz", "legacy", "0.0.4", "jam/7:test")
    previous = archive(tmp_path / "previous.tar.gz", "previous", "0.0.3", "jam/8:test")
    limited = archive(tmp_path / "limited.tar.gz", "limited", "0.0.4", "jam/8:test")
    out = tmp_path / "bundle"
    build(out, trust, ssh_image="fixture", engine="/bin/true", remote_archive=current,
          remote_previous_archive=previous, remote_legacy_archive=legacy,
          remote_limited_archive=limited)
    recipes = json.loads((out / "manifest.json").read_text())["recipes"]
    for recipe, role in (("remote-update-available", "previous"),
                         ("remote-legacy", "legacy"), ("remote-limited", "limited")):
        assert recipes[recipe]["environment"]["JAM_E2E_REMOTE_ARCHIVE"] == (
            "{bundle}/remote/" + role + ".tar.gz")
        assert (out / f"remote/{role}.tar.gz").read_bytes() == (
            tmp_path / f"{role}.tar.gz").read_bytes()
    with pytest.raises(AssertionError, match="previous must use the current protocol"):
        build(tmp_path / "wrong-role", trust, ssh_image="fixture", engine="/bin/true",
              remote_archive=current, remote_previous_archive=legacy)


def test_isolated_desktop_never_inherits_engine_configuration():
    worlds = recipes(peer_socket="/run/jam-peer.sock")["recipes"]
    for name in ("remote-connected", "usage-remote-account", "remote-persistence-disabled"):
        spec = worlds[name]
        assert set(spec["environment"]) == {"JAM_E2E_REMOTE_ARCHIVE"}
        peer = spec["services"][0]
        assert peer["expected_exit"] == 0
        args = peer["argv"]
        assert "--engine" not in args and "--image" not in args
        assert args[args.index("--socket") + 1] == "/run/jam-peer.sock"
        assert ("--forward-provider" in args) == name.startswith("usage-remote-")


def test_podman_provider_uses_same_forwarding_as_the_isolated_desktop():
    worlds = recipes(ssh_image="fixture", engine="/bin/podman")["recipes"]
    assert "--forward-provider" in worlds["usage-remote-account"]["services"][0]["argv"]
    assert "--forward-provider" not in worlds["remote-connected"]["services"][0]["argv"]


def test_vm_restores_cannot_modify_the_clean_template(tmp_path):
    from fixtures.vm_service import restore

    template = tmp_path / "source"
    template.mkdir()
    for name in ("seed.iso", "host-key.pub", "disk.qcow2", "id_ed25519"):
        (template / name).write_bytes(b"clean")
    (template / "id_ed25519").chmod(0o600)
    for n in range(2):
        guest, ssh = tmp_path / f"guest{n}", tmp_path / f"ssh{n}"
        guest.mkdir()
        ssh.mkdir()
        restore(template, guest, ssh)
        assert not (ssh / "id_ed25519").stat().st_mode & 0o077
        for path in [*guest.iterdir(), *ssh.iterdir()]:
            assert path.read_bytes() == b"clean"
            path.write_bytes(b"changed")


def test_guest_template_is_private_to_the_suite_or_the_explicit_runner(tmp_path):
    vm = dict(qemu="qemu", qemu_img="img", image="image", firmware="firmware")
    for template in (None, tmp_path / "clean"):
        spec = recipes(vm=vm, vm_template=template)["recipes"]["remote-connected"]
        command = spec["services"][0]["argv"]
        assert command[command.index("--template") + 1] == (str(template) if template else "{guest}")
    with pytest.raises(FileExistsError):
        build(tmp_path / "bundle", tmp_path, vm=vm, vm_template=tmp_path)
    with pytest.raises(ValueError, match="requires a VM"):
        build(tmp_path / "bundle", tmp_path, vm_template=tmp_path / "clean")


def test_guest_boot_overlaps_local_checks_and_failure_blocks_ssh(tmp_path):
    import subprocess
    from jam_e2e.bundle import warming_guest

    template = tmp_path / "clean"
    template.mkdir()
    vm = dict(qemu="qemu", qemu_img="img", firmware="firmware", image="image")
    bundle = tmp_path / "manifest.json"
    bundle.write_text(json.dumps(recipes(vm=vm, vm_template=template)))
    script = tmp_path / "vm_service.py"
    script.write_text("import sys\nassert '--checkpoint-only' in sys.argv\nsys.exit(9)\n")
    with warming_guest(bundle, ["remote-connected"]) as ready:
        ready(None)
        ready("native-reduced-motion")
        with pytest.raises(subprocess.CalledProcessError) as failed:
            ready("remote-connected")
        assert failed.value.returncode == 9
    with warming_guest(bundle, ["native-reduced-motion"]) as ready:
        ready("native-reduced-motion")
    (template / "disk.qcow2").touch()
    with warming_guest(bundle, ["remote-connected"]) as ready:
        ready("remote-connected")
