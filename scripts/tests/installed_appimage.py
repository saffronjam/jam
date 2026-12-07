#!/usr/bin/env python3
"""Open a downloaded AppImage twice and exercise its persistent shell."""
import argparse
import os
from pathlib import Path
import signal
import subprocess
import tempfile

from installed_app import Profile, wait_for


def exercise(image, root):
    profile = Profile(root, image, image)
    profile.env["APPIMAGE_EXTRACT_AND_RUN"] = "1"
    subprocess.run([image, "--cli", "--version"], env=profile.env, cwd=profile.home, check=True)
    (cli,) = (root / "data/jam/appimage-servers").glob("*/bin/jam")
    profile.cli = cli
    receipt = profile.socket.parent / "release.json"

    def session():
        if not profile.socket.is_socket() or not receipt.exists():
            return None
        state = profile.layout()
        for pane in state["panes"]:
            if Path(pane["cwd"]) == profile.repo and not pane["exited"] and pane.get("session_generation"):
                return pane["id"], pane["session_generation"]
        return None

    try:
        for i in range(2):
            process = subprocess.Popen([image, "--directory", profile.repo], cwd=profile.home,
                                       env=profile.env, start_new_session=True)
            try:
                def window():
                    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "jam"],
                                           env=profile.env, capture_output=True)
                    return found.returncode == 0
                wait_for(process, "a visible Jam window", window)
                current = wait_for(process, "a live terminal", session)
                if i == 0:
                    original = current
                elif current != original:
                    raise RuntimeError("The terminal changed after reopening the AppImage")
                command = f'test -r "$JAM_SKILL_PATH" && printf "appimage-%d\\n" "$(({20 + i} * 2))"\r'
                profile.call("pane", "send", "--pane", current[0], "--text", command)
                wait_for(process, "shell output and the installed skill", lambda:
                         f"appimage-{(20 + i) * 2}" in profile.capture(current[0]).splitlines())
            finally:
                if process.poll() is None:
                    os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=10)
    finally:
        profile.stop()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="jam-appimage-") as tmp:
        exercise(args.image.resolve(), Path(tmp).resolve())
    print("The AppImage retained a working shell across desktop launches.")
