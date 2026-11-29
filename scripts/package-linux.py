#!/usr/bin/env python3
"""Stage a native per-user Jam installation, including its matching local server."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile

from linux_desktop import desktop_entry

root = Path(__file__).resolve().parents[1]


def package(prefix, fixture_services=False, servers=None, release_dir=None):
    args = ["cargo", "build", "--locked", "--release", "-p", "jam-linux", "-p", "jam",
            "--features", "jam-linux/desktop" + (",jam-core/fixture-services" if fixture_services else "")]
    subprocess.run(args, check=True, cwd=root)
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    if not target.is_absolute():
        target = root / target
    bindir = prefix / "bin"
    bindir.mkdir(parents=True, exist_ok=True)
    for name in ("Jam", "jam", "jamd"):
        # A running desktop or daemon may still have the old executable mapped.
        with tempfile.TemporaryDirectory(dir=bindir) as stage:
            staged = Path(stage) / name
            shutil.copy2(target / "release" / name, staged)
            os.replace(staged, bindir / name)
    info = json.loads(subprocess.check_output([bindir / "jamd", "--build-info"], text=True))
    resources = prefix / "share/jam"
    resources.mkdir(parents=True, exist_ok=True)
    if servers is not None:
        bundled = resources / "servers"
        bundled.mkdir(exist_ok=True)
        for arch in ("x86_64", "aarch64"):
            archive = servers / f"{arch}.tar.gz"
            if not archive.exists() and release_dir is None:
                continue
            manifest = json.loads((servers / f"{arch}.json").read_text())
            with tarfile.open(archive, "r:gz") as tar:
                if (json.load(tar.extractfile("manifest.json")) != manifest or manifest["arch"] != arch
                        or manifest["server_build"] != info["build"] or manifest["protocol"] != info["protocol"]
                        or manifest["release_version"] != info["release_version"]):
                    raise ValueError(f"The {arch} server archive differs from this desktop build")
                for member in ("jam", "jamd", "SKILL.md"):
                    if hashlib.file_digest(tar.extractfile(member), "sha256").hexdigest() != manifest["files"][member]:
                        raise ValueError(f"Invalid {arch} server archive member {member}")
            shutil.copyfile(archive, bundled / archive.name)
            shutil.copyfile(servers / f"{arch}.json", bundled / f"{arch}.json")
    shutil.copytree(root / "assets/file-preview", prefix / "share/jam/file-preview", dirs_exist_ok=True)
    icons = prefix / "share/icons/hicolor/scalable/apps"
    icons.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / "assets/jam.svg", icons / "dev.saffronjam.Jam.svg")
    applications = prefix / "share/applications"
    applications.mkdir(parents=True, exist_ok=True)
    (applications / "dev.saffronjam.Jam.desktop").write_text(desktop_entry(bindir / "Jam"))
    if release_dir is not None:
        if servers is None or platform.machine() != "x86_64":
            raise ValueError("A desktop release requires x86-64 Linux and both matching server archives")
        marker = {"platform": "linux-desktop", "arch": "x86_64", "version": info["release_version"]}
        (resources / "release.json").write_text(json.dumps(marker) + "\n")
        shutil.copy2(root / "LICENSE", resources / "LICENSE")
        subprocess.run(["python3", "scripts/release/notices.py"], check=True, cwd=root)
        shutil.copy2(root / "build/DEPENDENCIES.txt", resources / "DEPENDENCIES.txt")
        release_dir.mkdir(parents=True, exist_ok=True)
        target = release_dir / f'Jam-v{marker["version"]}-linux-x86_64.tar.gz'
        with tarfile.open(target, "w:gz") as archive:
            for relative in ("bin/Jam", "bin/jam", "bin/jamd", "share/jam/file-preview",
                             "share/jam/servers/x86_64.tar.gz", "share/jam/servers/x86_64.json",
                             "share/jam/servers/aarch64.tar.gz", "share/jam/servers/aarch64.json",
                             "share/jam/release.json", "share/jam/LICENSE", "share/jam/DEPENDENCIES.txt",
                             "share/icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg"):
                archive.add(prefix / relative, arcname="Jam/" + relative)
        return target
    (resources / "release.json").unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prefix", type=Path, default=root / "build/linux")
    parser.add_argument("--fixture-services", action="store_true")
    parser.add_argument("--servers", type=Path, help="Directory of matching jamd release archives")
    parser.add_argument("--release-dir", type=Path, help="Write a managed desktop release archive")
    options = parser.parse_args()
    package(options.prefix.resolve(), options.fixture_services, options.servers, options.release_dir)
