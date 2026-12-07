"""Sign complete fixture releases containing real macOS and Linux installation assets."""

import argparse
import json
import os
import subprocess
import tarfile
import tempfile
from pathlib import Path

from services import load_config, signed_manifest


def sign(artifacts, trust, versions, daemon, rollback_version=None):
    info = json.loads(subprocess.check_output([str(daemon.resolve()), "--build-info"], text=True))
    config = load_config(trust / "services.json")
    for version in versions:
        directory = artifacts / ("v" + version)
        assets = []
        for platform, arch, name in (
            ("macos", "aarch64", f"Jam-v{version}-macos-arm64.zip"),
            ("linux", "aarch64", f"jam-v{version}-linux-aarch64.tar.gz"),
            ("linux", "x86_64", f"jam-v{version}-linux-x86_64.tar.gz"),
        ):
            path = directory / name
            if not path.is_file():
                raise ValueError("Missing real fixture installation asset: " + str(path))
            assets.append({"path": str(path), "name": name, "platform": platform, "arch": arch})
        signed_manifest(directory, config, version, info["protocol"], assets)
    if rollback_version:
        directory = artifacts / "rollback" / ("v" + rollback_version)
        name = f"Jam-v{rollback_version}-macos-arm64.zip"
        path = directory / name
        if not path.is_file():
            raise ValueError("Missing compiled rollback candidate: " + str(path))
        signed_manifest(directory, config, rollback_version, info["protocol"], [
            {"path": str(path), "name": name, "platform": "macos", "arch": "aarch64"},
        ])
    (artifacts / "fixture-releases.json").write_text(
        json.dumps({"schema": 1, "versions": versions, "protocol": info["protocol"],
                    "rollback_version": rollback_version}, indent=2)
        + "\n"
    )


def sign_linux(artifacts, trust, versions, daemon, rollback_version=None):
    info = json.loads(subprocess.check_output([str(daemon.resolve()), "--build-info"], text=True))
    config = load_config(trust / "services.json")
    releases = [(artifacts / ("v" + v), v) for v in versions]
    if rollback_version:
        releases.append((artifacts / "rollback" / ("v" + rollback_version), rollback_version))
    for directory, version in releases:
        assets = []
        for platform, arch, name in (
            ("linux-desktop", "x86_64", f"Jam-v{version}-linux-desktop-x86_64.tar.gz"),
            ("linux", "x86_64", f"jam-v{version}-linux-x86_64.tar.gz"),
            ("linux", "aarch64", f"jam-v{version}-linux-aarch64.tar.gz"),
        ):
            path = directory / name
            if not path.is_file():
                raise ValueError("Missing compiled Linux fixture artifact: " + str(path))
            assets.append({"path": str(path), "name": name, "platform": platform, "arch": arch})
        if directory.parent.name == "rollback":
            # Cargo can reuse a healthy same-version binary when variants
            # share a target directory. Verify the actual packaged executable.
            with tempfile.TemporaryDirectory(prefix="jam-rollback-check-") as temporary:
                root = Path(temporary)
                broken = root / "jamd"
                with tarfile.open(assets[0]["path"], "r:gz") as archive:
                    broken.write_bytes(archive.extractfile("Jam/bin/jamd").read())
                broken.chmod(0o700)
                env = {**os.environ, "HOME": temporary, "JAM_STATE_DIR": str(root / "state"),
                       "JAM_SOCKET": str(root / "jam.sock")}
                result = subprocess.run([broken], env=env, capture_output=True, timeout=5)
                if result.returncode == 0 or b"E2E candidate daemon startup failure" not in result.stderr:
                    raise ValueError("Rollback fixture must contain the failing candidate daemon")
        signed_manifest(directory, config, version, info["protocol"], assets, "manifest-linux-desktop")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--trust", type=Path, required=True)
    parser.add_argument("--versions", nargs=2, required=True)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--rollback-version")
    parser.add_argument("--linux-desktop", action="store_true")
    args = parser.parse_args()
    signer = sign_linux if args.linux_desktop else sign
    signer(args.artifacts, args.trust, args.versions, args.daemon, args.rollback_version)


if __name__ == "__main__":
    main()
