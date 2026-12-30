#!/usr/bin/env python3
"""Stage a native per-user Jam installation, including its matching local server."""
import argparse
import fcntl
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


ARCHITECTURES = ("x86_64", "aarch64")
MAC_SERVER = "macos-aarch64"


def validate_server(directory, arch, info, check_sources=False):
    archive = directory / f"{arch}.tar.gz"
    manifest = json.loads((directory / f"{arch}.json").read_text())
    with tarfile.open(archive, "r:gz") as tar:
        if (json.load(tar.extractfile("manifest.json")) != manifest or manifest["arch"] != arch.removeprefix("macos-")
                or manifest.get("platform", "linux") != ("macos" if arch == MAC_SERVER else "linux")
                or manifest["server_build"] != info["build"] or manifest["protocol"] != info["protocol"]
                or manifest["release_version"] != info["release_version"]):
            raise ValueError(f"The {arch} server archive differs from this desktop build")
        for member in ("jam", "jamd", "SKILL.md"):
            if hashlib.file_digest(tar.extractfile(member), "sha256").hexdigest() != manifest["files"][member]:
                raise ValueError(f"Invalid {arch} server archive member {member}")
        if check_sources and arch != MAC_SERVER:
            for member, source in {"SKILL.md": "skills/jam/SKILL.md", "install.py": "scripts/remote-install.py",
                                   "server-inspect.py": "scripts/server-inspect.py"}.items():
                if tar.extractfile(member).read() != (root / source).read_bytes():
                    raise ValueError(f"The bundled {member} differs from {source}")


def stage_server(source, destination, arch, info):
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination) as stage:
        staged = Path(stage)
        files = [f"{arch}.tar.gz", f"{arch}.json"]
        for name in files:
            shutil.copyfile(source / name, staged / name)
        validate_server(staged, arch, info)
        for name in files:
            os.replace(staged / name, destination / name)


def current_server(directory, arch, info):
    try:
        validate_server(directory, arch, info, check_sources=True)
    except (OSError, EOFError, KeyError, ValueError, tarfile.TarError):
        return False
    return True


def stage_dev_servers(prefix, required):
    resources = prefix / "share/jam"
    resources.mkdir(parents=True, exist_ok=True)
    with (resources / ".dev-servers.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX if required else fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("Remote server bundles are already being prepared. Skipping optional staging.")
            return
        prepare_dev_servers(prefix, resources / "servers", required)


def prepare_dev_servers(prefix, destination, required):
    info = json.loads(subprocess.check_output([prefix / "bin/jamd", "--build-info"], text=True))
    source = root / "build/remote"
    missing = []
    for arch in (*ARCHITECTURES, MAC_SERVER):
        if current_server(destination, arch, info):
            continue
        if current_server(source, arch, info):
            stage_server(source, destination, arch, info)
        else:
            # Never offer an old archive alongside a newer development client.
            for suffix in ("tar.gz", "json"):
                (destination / f"{arch}.{suffix}").unlink(missing_ok=True)
            if arch != MAC_SERVER:
                missing.append(arch)
    if required and missing:
        print("Building matching Linux servers for remote setup…", flush=True)
        subprocess.run(["bash", "scripts/remote-build", *missing], cwd=root, check=True)
        for arch in missing:
            stage_server(source, destination, arch, info)


def compile_desktop(fixture_services):
    args = ["cargo", "build", "--locked", "--release", "-p", "jam-linux", "-p", "jam",
            "--features", "jam-linux/desktop" + (",jam-core/fixture-services" if fixture_services else "")]
    subprocess.run(args, check=True, cwd=root)
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    if not target.is_absolute():
        target = root / target
    return target / "release"


def package(prefix, fixture_services=False, servers=None, release_dir=None, prebuilt_fixture=False):
    if prebuilt_fixture:
        if not (fixture_services and servers and release_dir):
            raise ValueError("Prebuilt fixtures require a full test release with server archives")
        binaries = root / "target/release"
    else:
        binaries = compile_desktop(fixture_services)
    bindir = prefix / "bin"
    bindir.mkdir(parents=True, exist_ok=True)
    for name in ("Jam", "jam", "jamd"):
        # A running desktop or daemon may still have the old executable mapped.
        with tempfile.TemporaryDirectory(dir=bindir) as stage:
            staged = Path(stage) / name
            shutil.copy2(binaries / name, staged)
            os.replace(staged, bindir / name)
    shutil.copyfile(root / "skills/jam/SKILL.md", bindir / "SKILL.md")
    info = json.loads(subprocess.check_output([bindir / "jamd", "--build-info"], text=True))
    resources = prefix / "share/jam"
    resources.mkdir(parents=True, exist_ok=True)
    architectures = (*ARCHITECTURES, MAC_SERVER)
    if fixture_services and servers and not (servers / f"{MAC_SERVER}.tar.gz").exists():
        architectures = ARCHITECTURES
    if servers is not None:
        for arch in architectures:
            if release_dir is not None or (servers / f"{arch}.tar.gz").exists():
                stage_server(servers, resources / "servers", arch, info)
    shutil.copytree(root / "assets/file-preview", prefix / "share/jam/file-preview", dirs_exist_ok=True)
    icons = prefix / "share/icons/hicolor/scalable/apps"
    icons.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / "assets/jam-logo.svg", icons / "dev.saffronjam.Jam.svg")
    symbols = prefix / "share/icons/hicolor/scalable/actions"
    symbols.mkdir(parents=True, exist_ok=True)
    for symbol in (root / "assets").glob("jam-*-symbolic.svg"):
        shutil.copy2(symbol, symbols)
    for symbol in (root / "assets/machine-icons").glob("*.svg"):
        shutil.copyfile(symbol, symbols / f"jam-machine-{symbol.stem}-symbolic.svg")
    shutil.copytree(root / "assets/machine-icons", resources / "machine-icons", dirs_exist_ok=True)
    applications = prefix / "share/applications"
    applications.mkdir(parents=True, exist_ok=True)
    (applications / "dev.saffronjam.Jam.desktop").write_text(desktop_entry(bindir / "Jam"))
    if release_dir is not None:
        if servers is None or platform.machine() != "x86_64":
            raise ValueError("A desktop release requires x86-64 Linux and matching server archives")
        marker = {"platform": "linux-desktop", "arch": "x86_64", "version": info["release_version"]}
        (resources / "release.json").write_text(json.dumps(marker) + "\n")
        shutil.copy2(root / "LICENSE", resources / "LICENSE")
        if not prebuilt_fixture:
            subprocess.run(["python3", "scripts/release/notices.py"], check=True, cwd=root)
        shutil.copy2(root / "build/DEPENDENCIES.txt", resources / "DEPENDENCIES.txt")
        release_dir.mkdir(parents=True, exist_ok=True)
        target = release_dir / f'Jam-v{marker["version"]}-linux-desktop-x86_64.tar.gz'
        with tarfile.open(target, "w:gz", compresslevel=1 if fixture_services else 9) as archive:
            for relative in ("bin/Jam", "bin/jam", "bin/jamd", "bin/SKILL.md", "share/jam/file-preview",
                             *(f"share/jam/servers/{arch}.{suffix}" for arch in architectures
                               for suffix in ("tar.gz", "json")),
                             "share/icons/hicolor/scalable/actions", "share/jam/machine-icons",
                             "share/jam/release.json", "share/jam/LICENSE", "share/jam/DEPENDENCIES.txt",
                             "share/icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg"):
                archive.add(prefix / relative, arcname="Jam/" + relative)
        return target
    (resources / "release.json").unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prefix", type=Path, default=root / "build/linux")
    parser.add_argument("--fixture-services", action="store_true")
    parser.add_argument("--prebuilt-fixture", action="store_true", help="Package compiled test binaries and notices")
    parser.add_argument("--servers", type=Path, help="Directory of matching jamd release archives")
    parser.add_argument("--release-dir", type=Path, help="Write a managed desktop release archive")
    parser.add_argument("--dev-servers", choices=("available", "required"), help="Stage matching remote servers for a development build")
    options = parser.parse_args()
    if options.dev_servers:
        stage_dev_servers(options.prefix.resolve(), required=options.dev_servers == "required")
    else:
        package(options.prefix.resolve(), options.fixture_services, options.servers, options.release_dir, options.prebuilt_fixture)
