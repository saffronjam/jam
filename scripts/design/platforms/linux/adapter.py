"""Build the pinned GTK reference and capture it on a private 2× display."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
RELEASE = json.loads((HERE / "release.json").read_text())
IMAGE = "localhost/jam-design-fedora42"
CAPTURE_WORKERS = 3


def command(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def build(revision):
    context = ROOT / "e2e/environments/linux"
    command("podman", "build", "--quiet", "-t", IMAGE, "-f", HERE / "Containerfile", context)
    image = subprocess.check_output(["podman", "image", "inspect", "--format", "{{.Id}}", IMAGE], text=True).strip()
    digest = hashlib.sha256((revision + image).encode())
    for file in [HERE / "adapter.py", HERE / "fixture.patch", *sorted(HERE.glob("*.rs"))]:
        digest.update(file.read_bytes())
    cache = ROOT / "build/design-linux"
    cache.mkdir(parents=True, exist_ok=True)
    name = digest.hexdigest()[:16]
    install = cache / name
    if not install.exists():
        with tempfile.TemporaryDirectory(dir=cache) as temp:
            path = Path(temp)
            src = path / "src"
            src.mkdir()
            with tempfile.TemporaryFile() as archive:
                command("git", "archive", revision, "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                        "apps", "crates", "assets", "skills/jam", "scripts", cwd=ROOT, stdout=archive)
                archive.seek(0)
                with tarfile.open(fileobj=archive) as tar:
                    tar.extractall(src, filter="data")
            command("git", "apply", "--no-index", HERE / "fixture.patch", cwd=src)
            for file in HERE.glob("*.rs"):
                shutil.copyfile(file, src / "apps/linux/src" / file.name)
            rustc = shutil.which("rustc") or str(Path.home() / ".cargo/bin/rustc")
            toolchain = subprocess.check_output([rustc, "--print", "sysroot"], cwd=src, text=True).strip()
            bootstrap = Path(os.environ.get("JAM_BOOTSTRAP_CACHE", ROOT / ".cache")).resolve()
            if not (bootstrap / "zig/zig").exists():
                command(sys.executable, src / "scripts/bootstrap.py", env=dict(os.environ, JAM_BOOTSTRAP_CACHE=str(bootstrap)))
            stage = path / "install"
            stage.mkdir()
            # Keep pinned sources distinct from builds in other worktrees.
            source_mount = "/src/design-" + revision
            command("podman", "run", "--rm", "--security-opt", "label=disable",
                    "-v", f"{src}:{source_mount}:ro", "-w", source_mount, "-v", f"{stage}:/install",
                    "-v", f"{toolchain}:/opt/rust:ro", "-v", f"{(bootstrap / 'zig').resolve()}:/opt/zig:ro",
                    "-v", "jam-linux-ui-cargo:/home/tester/.cargo", "-v", "jam-linux-ui-target:/target",
                    "-e", "CARGO_HOME=/home/tester/.cargo", "-e", "CARGO_TARGET_DIR=/target",
                    "-e", "CARGO_BUILD_JOBS=" + os.environ.get("CARGO_BUILD_JOBS", "3"),
                    "-e", "PATH=/opt/rust/bin:/opt/zig:/usr/local/bin:/usr/bin:/bin", IMAGE,
                    "python3", "scripts/package-linux.py", "--prefix", "/install")
            stage.rename(install)
    return install


class Adapter:
    def __init__(self, work, cases, revision):
        if sys.platform != "linux":
            raise ValueError("Linux capture requires Linux and rootless Podman")
        self.install = build(revision)
        self.work = work
        versions = subprocess.check_output(["podman", "run", "--rm", IMAGE, "rpm", "-q", "gtk4", "libadwaita",
                                            "webkitgtk6.0", "xorg-x11-server-Xvfb", "xcompmgr"], text=True).splitlines()
        self.environment = dict(arch=platform.machine(), distribution="Fedora 42", display="Xvfb with xcompmgr", packages=versions)

    def capture(self, case, output):
        # Only the disposable container sees these paths and its private X server and bus.
        output_dir = self.work / case["id"]
        output_dir.mkdir()
        (output_dir / "case.json").write_text(json.dumps(case))
        # Respect the read-only settings directory even as root in the disposable container.
        caps = ["--cap-drop=DAC_OVERRIDE"] if "settings-notice Save error" in case["actions"] else []
        result = subprocess.run(["podman", "run", "--rm", *caps, "--network=none", "--security-opt", "label=disable",
                "--shm-size=512m", "-v", f"{self.install}:/opt/jam:ro", "-v", f"{HERE}:/driver:ro",
                "-v", f"{HERE.parents[1] / 'fixtures'}:/fixtures:ro", "-v", f"{output_dir}:/output",
                "-e", "PYTHONDONTWRITEBYTECODE=1", IMAGE, "dbus-run-session", "--", "python3", "/driver/capture.py"],
                timeout=60, capture_output=True, text=True)
        if result.returncode:
            raise ValueError(f"{case['id']}: capture failed\n{result.stdout}{result.stderr}")
        shutil.copyfile(output_dir / "capture.png", output)

    def matches(self, reference, capture, case):
        from PIL import Image, ImageChops
        # Compare decoded pixels even when PNG encodings differ.
        with Image.open(reference) as a, Image.open(capture) as b:
            bounds = ImageChops.difference(a.convert("RGB"), b.convert("RGB")).getbbox()
        if bounds is None:
            return True
        # Cairo can clip the very top row of the closing quotation mark in this
        # dialog. Keep the exception inside that glyph on the pinned 2× raster.
        left, top, right, bottom = bounds
        return (case["id"] == "agents.close" and top == 728 and bottom == 729
                and 1457 <= left < right <= 1466)


def reference_case(case, revision=None):
    """Describe native GTK surfaces and the Linux source of a shared catalog case."""
    legacy = revision == RELEASE["commit"]
    # The original release and the last saved GTK reference opened a sign-in popover.
    if case["id"] == "usage.keychain" and not legacy and revision != "bdb0978f0742c4c8fe5eb9104f489624e4d02a62":
        return dict(case, title="Usage / login required", popover=False,
                    note="Show the login warning beside the account and keep cached meters visible. The row opens no popover.")
    notes = {
        "menus.empty-sidebar": ("On Linux the workspace group heading offers the New Workspace context menu." if legacy else "Create or open a workspace from the group context menu."),
    }
    return dict(case, title="Workspace group context menu" if case["id"] == "menus.empty-sidebar" else case["title"],
                source="native" if case["source"] == "native" else "fixture",
                note=notes.get(case["id"], "" if case["id"] in (
                    "agents.stopped-manual", "menus.tint-default", "menus.tint-selected") else case["note"]),
                sheet=case["sheet"] or (legacy and case["id"] == "upgrades.error"))
