"""Use the run's native observers in CI and compile on demand locally."""
from functools import cache
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def _compile(source, target):
    subprocess.run(["/usr/bin/swiftc", str(source), "-o", str(target)], check=True, timeout=90)


def _binary(directory, source):
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    return directory / f"{source.stem}-{digest}"


def build_observers(sources, directory):
    directory.mkdir()
    for source in sorted(sources.glob("*.swift")):
        _compile(source, _binary(directory, source))


@cache
def _directory():
    return tempfile.TemporaryDirectory(prefix="jam-observers-")


@cache
def _local_observer(source):
    target = Path(_directory().name) / source.stem
    _compile(source, target)
    return str(target)


def observer(source: Path) -> str:
    directory = os.environ.get("JAM_E2E_OBSERVERS")
    if not directory:
        return _local_observer(source)
    target = _binary(Path(directory), source)
    if not target.is_file() or not os.access(target, os.X_OK):
        raise FileNotFoundError(f"Missing executable for {source.name}: {target}")
    return str(target)


if __name__ == "__main__":
    build_observers(Path(__file__).parents[1] / "native/macos", Path(sys.argv[1]))
