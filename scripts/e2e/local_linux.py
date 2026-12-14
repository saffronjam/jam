"""Run the CI release producer at HEAD in rootless Linux build containers."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def run(*args):
    subprocess.run(args, check=True)


def build(stage, revision, destination, toolchain, zig):
    if destination.exists():
        return
    cache = stage / "fixture-cache"
    cache.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="releases-", dir=stage) as temporary:
        root = Path(temporary)
        checkout = root / "checkout"
        run("git", "clone", "--local", "--no-hardlinks", "--no-checkout", "--quiet", ".", checkout)
        run("git", "-C", checkout, "checkout", "--quiet", "--detach", revision)
        shutil.copytree(stage / "e2e-trust", checkout / "build/e2e-trust")
        # Create bind points as the developer so the checkout is removable
        # even when the builder maps root to a subordinate UID.
        for name in ("fixture-cargo", "fixture-tools", "fixture-target", "variants"):
            (checkout / ".cache" / name).mkdir(parents=True)
        common = ["podman", "run", "--rm", "--userns=keep-id", "--security-opt", "label=disable",
                  "--cpus=2", "--memory=4g", "-v", f"{checkout}:/work", "-w", "/work",
                  "-e", "HOME=/tmp", "-e", "CARGO_PROFILE_RELEASE_OPT_LEVEL=0",
                  "-e", "CARGO_PROFILE_RELEASE_LTO=false", "-e", "CARGO_PROFILE_RELEASE_STRIP=debuginfo",
                  "-e", "CARGO_BUILD_JOBS=2", "-e", "CARGO_HOME=/work/.cache/fixture-cargo",
                  "-e", "CARGO_TARGET_DIR=/work/.cache/fixture-target",
                  "-e", "JAM_BOOTSTRAP_CACHE=/work/.cache/fixture-tools"]
        (cache / "fixture-cargo").mkdir(exist_ok=True)
        common += ["-v", f"{cache / 'fixture-cargo'}:/work/.cache/fixture-cargo"]
        # Create the toolchain link before the two server builders start.
        tools = checkout / ".cache/fixture-tools"
        (tools / zig.name).mkdir()
        (tools / "zig").symlink_to(zig.name)
        common += ["-v", f"{zig}:/work/.cache/fixture-tools/{zig.name}:ro"]
        producer = ["python3", "scripts/e2e/release_fixtures.py"]

        def compile_platform(platform):
            target = cache / platform
            target.mkdir(exist_ok=True)
            with tempfile.TemporaryDirectory(dir=root) as variants:
                mounts = ["-v", f"{target}:/work/.cache/fixture-target",
                          "-v", f"{variants}:/work/.cache/variants"]
                if platform == "desktop":
                    run(*common, *mounts, "-v", f"{toolchain}:/opt/rust:ro",
                        "--entrypoint", "/bin/bash", "localhost/jam-e2e-terminal-build",
                        "-ec", f'export PATH="/opt/rust/bin:/work/.cache/fixture-tools/{zig.name}:$PATH"; exec "$@"',
                        "bash", *producer, "compile")
                else:
                    run(*common, *mounts, "-e", f"CARGO_BUILD_TARGET={platform}-unknown-linux-gnu",
                        "-e", "RUSTUP_TOOLCHAIN=1.97.1", "localhost/jam-e2e-server-build", *producer, "servers")

        # Cargo targets and variant sources are private to each platform.
        # The three jobs publish different files in the release tree.
        with ThreadPoolExecutor(max_workers=3) as pool:
            list(pool.map(compile_platform, ("x86_64", "aarch64", "desktop")))
        run(*common, "--entrypoint", "python3", "localhost/jam-e2e-wayland", *producer[1:], "package")
        # Publish only a complete signed set. Interrupted builds leave no reusable installation.
        ready = root / "complete"
        ready.mkdir()
        (checkout / "build/e2e-input").rename(ready / "releases")
        (checkout / "build/desktops/0.0.4/build/desktop").rename(ready / "desktop")
        ready.rename(destination)


if __name__ == "__main__":
    stage, revision, destination, toolchain, zig = sys.argv[1:]
    build(Path(stage), revision, Path(destination), Path(toolchain), Path(zig))
