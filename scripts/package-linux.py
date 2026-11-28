#!/usr/bin/env python3
"""Stage a native per-user Jam installation, including its matching local server."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parents[1]


def package(prefix, fixture_services=False):
    args = ["cargo", "build", "--locked", "--release", "-p", "jam-linux", "-p", "jam",
            "--features", "jam-linux/desktop" + (",jam-core/fixture-services" if fixture_services else "")]
    subprocess.run(args, check=True, cwd=root)
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    if not target.is_absolute():
        target = root / target
    bindir = prefix / "bin"
    bindir.mkdir(parents=True, exist_ok=True)
    for name in ("Jam", "jam", "jamd"):
        shutil.copy2(target / "release" / name, bindir / name)
    icons = prefix / "share/icons/hicolor/scalable/apps"
    icons.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(root / "assets/jam.svg", icons / "dev.saffronjam.Jam.svg")
    applications = prefix / "share/applications"
    applications.mkdir(parents=True, exist_ok=True)
    executable = str(bindir / "Jam")
    # The desktop entry and its Exec argument each have a separate escape layer.
    for char in ('\\', '"', chr(96), '$'):
        executable = executable.replace(char, '\\' + char)
    executable = executable.replace('\\', '\\\\').replace('%', '%%')
    (applications / "dev.saffronjam.Jam.desktop").write_text(
        '[Desktop Entry]\nType=Application\nName=Jam\n'
        f'Exec="{executable}"\nIcon=dev.saffronjam.Jam\n'
        'Terminal=false\nCategories=System;TerminalEmulator;\n'
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prefix", type=Path, default=root / "build/linux")
    parser.add_argument("--fixture-services", action="store_true")
    options = parser.parse_args()
    package(options.prefix.resolve(), options.fixture_services)
