"""Invoke the shipped CLI from both fixture setup and live observations."""

import json
import subprocess


# The CLI uploads and verifies a real server archive before it can even
# report that a running session prevents the update on an emulated guest.
INSTALL_TIMEOUT = 90


def invoke(cli, args, *, timeout, env=None):
    if args[:2] == ("remote", "install"):
        timeout = INSTALL_TIMEOUT
    try:
        result = subprocess.run(
            [str(cli), "--json", *map(str, args)],
            env=env, check=True, text=True, capture_output=True, timeout=timeout,
        )
    except subprocess.CalledProcessError as error:
        error.add_note("Public CLI error: " + error.stderr)
        raise
    return json.loads(result.stdout)
