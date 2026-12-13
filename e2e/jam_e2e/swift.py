"""Compile each native observer once per test process."""
from functools import cache
from pathlib import Path
import subprocess
import tempfile


@cache
def _directory():
    return tempfile.TemporaryDirectory(prefix="jam-observers-")


@cache
def observer(source: Path) -> str:
    target = Path(_directory().name) / source.stem
    subprocess.run(["/usr/bin/swiftc", str(source), "-o", str(target)], check=True, timeout=90)
    return str(target)
