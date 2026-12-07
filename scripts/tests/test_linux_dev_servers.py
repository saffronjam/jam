import fcntl
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch


scripts = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("package_linux", scripts / "package-linux.py")
packaging = importlib.util.module_from_spec(spec)
with patch.object(sys, "path", [str(scripts), *sys.path]):
    spec.loader.exec_module(packaging)


class DevServerTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.prefix = self.root / "build/linux"
        self.source = self.root / "build/remote"
        self.destination = self.prefix / "share/jam/servers"
        self.info = {"build": "current", "protocol": "p", "release_version": "1"}
        self.members = {"jam": b"client", "jamd": b"daemon", "SKILL.md": b"skill",
                        "install.py": b"install", "server-inspect.py": b"inspect"}
        for path, member in [("skills/jam/SKILL.md", "SKILL.md"), ("scripts/remote-install.py", "install.py"),
                             ("scripts/server-inspect.py", "server-inspect.py")]:
            file = self.root / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(self.members[member])
        self.enterContext(patch.object(packaging, "root", self.root))
        self.enterContext(patch.object(packaging.subprocess, "check_output", side_effect=lambda *a, **kw: json.dumps(self.info)))

    def write_archive(self, arch, build="current"):
        self.source.mkdir(parents=True, exist_ok=True)
        manifest = {"arch": arch.removeprefix("macos-"), "platform": "macos" if arch == "macos-aarch64" else "linux", "server_build": build, "release_version": "1", "protocol": "p",
                    "files": {k: hashlib.sha256(self.members[k]).hexdigest() for k in ("jam", "jamd", "SKILL.md")}}
        data = json.dumps(manifest).encode()
        (self.source / f"{arch}.json").write_bytes(data)
        with tarfile.open(self.source / f"{arch}.tar.gz", "w:gz") as tar:
            for name, blob in {**self.members, "manifest.json": data}.items():
                member = tarfile.TarInfo(name)
                member.size = len(blob)
                tar.addfile(member, io.BytesIO(blob))

    def test_optional_staging_skips_an_active_bundle_build(self):
        resources = self.prefix / "share/jam"
        resources.mkdir(parents=True)
        with (resources / ".dev-servers.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            subprocess.run([sys.executable, str(scripts / "package-linux.py"),
                            "--prefix", str(self.prefix), "--dev-servers", "available"],
                           check=True, timeout=5)

    def test_partial_bundle_builds_missing_architecture_and_reuses_install(self):
        self.write_archive("x86_64")
        with patch.object(packaging.subprocess, "run") as build:
            packaging.stage_dev_servers(self.prefix, required=False)
            build.assert_not_called()
            self.assertTrue(packaging.current_server(self.destination, "x86_64", self.info))
            build.side_effect = lambda *a, **kw: self.write_archive("aarch64")
            packaging.stage_dev_servers(self.prefix, required=True)
            self.assertTrue(packaging.current_server(self.destination, "aarch64", self.info))
            packaging.stage_dev_servers(self.prefix, required=True)
            build.assert_called_once_with(["bash", "scripts/remote-build", "aarch64"], cwd=self.root, check=True)

    def test_matching_macos_archive_is_staged_on_linux(self):
        self.write_archive("macos-aarch64")
        packaging.stage_dev_servers(self.prefix, required=False)
        self.assertTrue(packaging.current_server(self.destination, "macos-aarch64", self.info))
        self.info["build"] = "newer"
        packaging.stage_dev_servers(self.prefix, required=False)
        self.assertFalse((self.destination / "macos-aarch64.tar.gz").exists())

    def test_outdated_or_corrupt_archive_is_never_offered_to_a_remote(self):
        self.write_archive("x86_64")
        packaging.stage_dev_servers(self.prefix, required=False)
        self.write_archive("aarch64")
        (self.source / "aarch64.tar.gz").write_bytes(b"partial download")
        self.info["build"] = "newer"
        packaging.stage_dev_servers(self.prefix, required=False)
        self.assertEqual(list(self.destination.iterdir()), [])
