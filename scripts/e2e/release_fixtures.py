"""Compile each desktop alongside the Linux servers, then assemble matching releases."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import platform
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

from prepare_variant import prepare

ROOT = Path(__file__).resolve().parents[2]
TRUST = ROOT / "build/e2e-trust"
RELEASES = ROOT / "build/e2e-input"
ARCHIVE = ROOT / "build/compiled-desktops.tar"
MAC = sys.platform == "darwin"


def run(*command, cwd=ROOT, **kwargs):
    subprocess.run(command, cwd=cwd, check=True, **kwargs)


def prepare_source(sources, name, version, **options):
    source = sources / name
    target = ROOT / ".cache/fixture-target"
    prepare(ROOT, source, version, target, **options)
    # A distinct trust path makes Cargo rebuild even a same-version sibling.
    (source / "trust").symlink_to(TRUST, target_is_directory=True)
    env = dict(os.environ, JAM_FIXTURE_ORIGIN="https://localhost:49651",
               JAM_FIXTURE_CA_FILE=str(source / "trust/ca.pem"),
               JAM_FIXTURE_UPDATE_KEY_FILE=str(source / "trust/update-public-key.hex"))
    return source, env


def compile_servers(base, target):
    arch = os.environ.get("CARGO_BUILD_TARGET", platform.machine()).split("-")[0]
    run("cargo", "fetch", "--locked")
    for name, version, options in [
        ("v" + base, base, {}), ("v" + target, target, {}),
        ("rollback/v" + target, target, {"failing_daemon": True}),
        ("previous", "0.0.3", {}), ("incompatible", base, {"wire_protocol": "jam/6:e2e-incompatible"}),
        ("limited", base, {"limited_capabilities": True}),
    ]:
        source, env = prepare_source(ROOT / ".cache/variants", name, version, **options)
        run("python3", "scripts/remote-build.py", "--fixture-services", cwd=source, env=env)
        directory = RELEASES / name
        directory.mkdir(parents=True, exist_ok=True)
        built = source / "build/remote"
        if name in ("previous", "incompatible", "limited"):
            shutil.copy2(built / f"{arch}.tar.gz", directory / f"jam-{name}-linux-{arch}.tar.gz")
        else:
            remote = directory / "remote"
            remote.mkdir(exist_ok=True)
            for suffix in ("tar.gz", "json", "snapshot"):
                shutil.copy2(built / f"{arch}.{suffix}", remote)
        shutil.copy2(source / "fixture-variant.json", directory / f"fixture-variant-{arch}.json")


def compile_variant(sources, version, broken, archive, scratch):
    name = "rollback" if broken else version
    source, env = prepare_source(sources, name, version, failing_daemon=broken)
    files = ["Cargo.toml", "fixture-variant.json", "build/DEPENDENCIES.txt"]
    if MAC:
        # Only Rust differs across the three installations. Keep the Swift
        # object private to this build, then link it against each native library.
        env["JAM_FIXTURE_SWIFT_DIR"] = scratch
        run("scripts/release/build-macos.sh", "--compile-only", "--fixture-services", cwd=source, env=env)
        files += ["apps/macos/.build/release/Jam", "build/signed-server",
                  "build/remote", "target/release/examples/snapshot_fixture"]
    else:
        run("python3", "scripts/package-linux.py", "--fixture-services", cwd=source, env=env)
        run("python3", "scripts/release/notices.py", cwd=source)
        files += ["target/release/" + binary for binary in ("Jam", "jam", "jamd")]
    # Capture binaries before the next variant reuses Cargo's output directory.
    for path in files:
        archive.add(source / path, arcname=f"{name}/{path}")


def package_variant(sources, version, broken, revision):
    name = "rollback" if broken else version
    source = sources / name
    metadata = source / "fixture-variant.json"
    variant = json.loads(metadata.read_text())
    if (variant["source_commit"], variant["version"], variant["failing_daemon"]) != (revision, version, broken):
        raise ValueError(f"Incorrect compiled fixture identity for {name}")
    for path in ("assets", "LICENSE", "scripts", "skills", "apps/macos/Info.plist"):
        dest = source / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        if (ROOT / path).is_dir():
            shutil.copytree(ROOT / path, dest, ignore=shutil.ignore_patterns("__pycache__", "node_modules"))
        else:
            shutil.copy2(ROOT / path, dest)
    out = (RELEASES / "rollback" if broken else RELEASES) / ("v" + version)
    for arch in ("x86_64", "aarch64"):
        shutil.copy2(out / f"remote/{arch}.tar.gz", out / f"jam-v{version}-linux-{arch}.tar.gz")
    if MAC:
        shutil.copytree(out / "remote", source / "build/remote", dirs_exist_ok=True)
        run("scripts/release/build-macos.sh", "--package-only", cwd=source)
        run("python3", "scripts/e2e/verify_remote_builds.py", source / "build/packaging/Jam.app")
        shutil.copy2(source / f"build/release/Jam-v{version}-macos-arm64.zip", out)
        shutil.copy2(metadata, out / "fixture-variant-macos-arm64.json")
    else:
        run("python3", "scripts/package-linux.py", "--fixture-services", "--prebuilt-fixture",
            "--prefix", source / "build/desktop", "--servers", out / "remote", "--release-dir", out,
            cwd=source)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=("servers", "compile", "package"))
    args = parser.parse_args()
    base, target = "0.0.4", "0.0.5"
    variants = [(base, False), (target, False), (target, True)]
    if args.stage == "servers":
        return compile_servers(base, target)
    if args.stage == "compile":
        run("cargo", "fetch", "--locked")
        with (tempfile.TemporaryDirectory(dir=ROOT / "build") as scratch,
              tarfile.open(ARCHIVE, "w", dereference=True) as archive):
            for version, broken in variants:
                compile_variant(ROOT / ".cache/variants", version, broken, archive, scratch)
        return
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    sources = ROOT / "build/desktops"
    sources.mkdir()
    with tarfile.open(ARCHIVE) as archive:
        archive.extractall(sources, filter="data")
    # Each compiled variant has its own source and release directories.
    # Wait for all three verifications before signing a shared manifest.
    with ThreadPoolExecutor(max_workers=len(variants)) as pool:
        builds = [pool.submit(package_variant, sources, version, broken, revision)
                  for version, broken in variants]
        for build in builds:
            build.result()
    if MAC:
        app = sources / base / "build/packaging/Jam.app"
        daemon = app / "Contents/MacOS/jamd"
        run("python3", "scripts/tests/upgrade_transaction.py", "--cli", app / "Contents/Resources/bin/jam",
            "--signing-key", TRUST / "update-key.pem")
        unmanaged = RELEASES / "unmanaged"
        unmanaged.mkdir()
        copy = sources / "unmanaged/Jam.app"
        run("ditto", app, copy)
        (copy / "Contents/Resources/release.json").unlink()
        run("codesign", "--force", "--sign", "-", copy)
        run("codesign", "--verify", "--deep", "--strict", copy)
        run("ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", copy, unmanaged / "Jam-macos-arm64.zip")
    else:
        daemon = sources / base / "build/desktop/bin/jamd"
    run("python3", "e2e/fixtures/sign_releases.py", *([] if MAC else ["--linux-desktop"]),
        "--artifacts", RELEASES, "--trust", TRUST, "--versions", base, target,
        "--rollback-version", target, "--daemon", daemon)


if __name__ == "__main__":
    main()
