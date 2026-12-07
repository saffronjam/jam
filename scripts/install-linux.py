#!/usr/bin/env python3
"""Verify a downloaded Jam desktop release and install it for the current Linux user."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile

from linux_desktop import desktop_entry


def verified_asset(archive, manifest, signature, public_key, scratch):
    der = bytes.fromhex("302a300506032b6570032100") + bytes.fromhex(public_key.strip())
    sig = bytes.fromhex(signature.read_text().strip())
    if len(der) != 44 or len(sig) != 64:
        raise ValueError("Invalid release signature or public key")
    (scratch / "key.der").write_bytes(der)
    (scratch / "signature.bin").write_bytes(sig)
    signed = manifest.read_bytes()
    (scratch / "manifest.json").write_bytes(signed)
    subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                    "-inkey", scratch / "key.der", "-sigfile", scratch / "signature.bin",
                    "-in", scratch / "manifest.json"], check=True)
    release = json.loads(signed)
    version = release["version"]
    if release["schema"] != 1 or not re.fullmatch(r"(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}", version):
        raise ValueError("Unsupported release manifest")
    names = {f"Jam-v{version}-linux-desktop-x86_64.tar.gz", f"Jam-v{version}-linux-x86_64.tar.gz"}
    assets = [a for a in release["assets"] if a["platform"] == "linux-desktop" and a["arch"] == "x86_64"]
    if len(assets) != 1 or archive.name not in names or assets[0]["name"] != archive.name:
        raise ValueError("The signed manifest does not identify this Linux desktop archive")
    size = assets[0]["size"]
    if not isinstance(size, int) or not 0 < size <= 2 * 1024**3:
        raise ValueError("Invalid signed archive size")
    verified = scratch / "archive.tar.gz"
    digest = hashlib.sha256()
    with archive.open("rb") as stream, verified.open("xb") as copy:
        if os.fstat(stream.fileno()).st_size != size:
            raise ValueError("Desktop archive checksum differs from the signed manifest")
        remaining = size
        while remaining:
            data = stream.read(min(1024 * 1024, remaining))
            if not data:
                raise ValueError("Incomplete desktop archive")
            digest.update(data)
            copy.write(data)
            remaining -= len(data)
        if stream.read(1) or digest.hexdigest() != assets[0]["sha256"]:
            raise ValueError("Desktop archive checksum differs from the signed manifest")
    return version, verified


def install(archive, manifest, signature, public_key):
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("This desktop release requires x86-64 Linux")
    home = Path.home()
    data = Path(os.environ.get("XDG_DATA_HOME", ""))
    if not data.is_absolute():
        data = home / ".local/share"
    parent = data / "jam"
    parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    destination = parent / "desktop"
    launcher = data / "applications/dev.saffronjam.Jam.desktop"
    icon = data / "icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg"
    with (parent / "desktop-install.lock").open("a+b") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if os.path.lexists(destination):
            raise FileExistsError(f"Jam is already installed at {destination}. Use Check for Updates in Settings.")
        for entry in (launcher, icon):
            if os.path.lexists(entry):
                raise FileExistsError(f"An existing desktop entry occupies {entry}")
        with tempfile.TemporaryDirectory(prefix=".install-", dir=parent) as tmp:
            scratch = Path(tmp)
            version, verified = verified_asset(archive, manifest, signature, public_key, scratch)
            with tarfile.open(verified, "r:gz") as tar:
                seen = set()
                for member in tar:
                    path = PurePosixPath(member.name)
                    if (not path.parts or path.parts[0] != "Jam" or ".." in path.parts or path in seen
                            or not (member.isdir() or member.isreg())):
                        raise ValueError(f"Unexpected archive member {member.name}")
                    seen.add(path)
                    target = scratch.joinpath(*path.parts)
                    if member.isdir():
                        target.mkdir(parents=True, exist_ok=True)
                    else:
                        target.parent.mkdir(parents=True, exist_ok=True)
                        with tar.extractfile(member) as source, target.open("xb") as output:
                            shutil.copyfileobj(source, output)
                        target.chmod(0o755 if member.mode & 0o100 else 0o644)
            prefix = scratch / "Jam"
            marker = json.loads((prefix / "share/jam/release.json").read_text())
            if marker != {"platform": "linux-desktop", "arch": "x86_64", "version": version}:
                raise ValueError("Desktop release metadata differs from the signed manifest")
            for name in ("Jam", "jam", "jamd"):
                path = prefix / "bin" / name
                if not path.is_file() or not os.access(path, os.X_OK):
                    raise ValueError(f"Missing executable {name}")
            icon_source = Path("share/icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg")
            if not (prefix / icon_source).is_file():
                raise ValueError("Missing desktop icon")
            links = []
            try:
                launcher.parent.mkdir(parents=True, exist_ok=True)
                with launcher.open("x") as entry:
                    links.append(launcher)
                    entry.write(desktop_entry(destination / "bin/Jam"))
                icon.parent.mkdir(parents=True, exist_ok=True)
                icon.symlink_to(destination / icon_source)
                links.append(icon)
                prefix.rename(destination)
            except BaseException:
                for link in reversed(links):
                    link.unlink(missing_ok=True)
                raise
    return destination


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--signature", type=Path)
    args = parser.parse_args()
    directory = args.archive.parent
    key = Path(__file__).resolve().parents[1] / "assets/update-public-key.hex"
    print(install(args.archive, args.manifest or directory / "manifest-linux-desktop.json",
                  args.signature or directory / "manifest-linux-desktop.sig", key.read_text()))
