"""Fetch an immutable Debian cloud image, checking its independently pinned digest."""

import argparse
import hashlib
import os
import tempfile
from pathlib import Path
from urllib.request import urlopen

IMAGE = "debian-12-genericcloud-arm64-20261117-2665.qcow2"
URL = "https://cloud.debian.org/images/cloud/bookworm/20261117-2665/" + IMAGE
SHA512 = (
    "32d67577a3d5631839edb684da1c3b28018c3660285a73368b047321cc530a49f"
    "205b042373ff8b5852f6a43df2342014b1dbb260b7cd1289e44a367e699b9b0"
)


def digest(path):
    result = hashlib.sha512()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


AMD64_IMAGE = "debian-12-genericcloud-amd64-20261117-2665.qcow2"
AMD64_SHA512 = (
    "946b917a37882f16e5b3b0b2cbe5744637d0cd36190b5b53cbb21d14a54557d5b"
    "45e9e523021b8f52c1707dbe470489f3515458e0680ded76ee2574b4a8daf1b"
)


def fetch(output, arch="arm64"):
    images = {"arm64": (URL, SHA512),
              "amd64": (URL.rsplit("/", 1)[0] + "/" + AMD64_IMAGE, AMD64_SHA512)}
    url, expected = images[arch]
    if output.exists():
        if digest(output) != expected:
            raise ValueError("Existing VM image differs from the pinned Debian image")
        return
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(
        prefix=output.name + ".", suffix=".partial", dir=output.parent, delete=False
    ) as stream:
        partial = Path(stream.name)
        try:
            with urlopen(url, timeout=60) as response:
                for block in iter(lambda: response.read(1024 * 1024), b""):
                    stream.write(block)
            stream.flush()
            if digest(partial) != expected:
                raise ValueError("Downloaded Debian VM image failed SHA-512 verification")
            os.replace(partial, output)
        finally:
            partial.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--arch", choices=("arm64", "amd64"), default="arm64")
    args = parser.parse_args()
    fetch(args.output, args.arch)
