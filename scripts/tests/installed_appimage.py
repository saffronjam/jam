#!/usr/bin/env python3
"""Open the installed AppImage, exercise file previews, and reconnect to its shell."""
import argparse
import os
import signal
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from appimage_previews import verify as verify_previews
from installed_app import Profile, wait_for


def exercise(image, root, *, fuse=False, sandbox_unavailable=False):
    profile = Profile(root, image, image)
    profile.env["GTK_A11Y"] = "atspi"
    if not fuse:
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
                    found = subprocess.run([shutil.which("xdotool"), "search", "--onlyvisible", "--class", "jam"],
                                           env=profile.env, capture_output=True)
                    return found.returncode == 0
                wait_for(process, "a visible Jam window", window)
                current = wait_for(process, "a live terminal", session)
                if i == 0:
                    original = current
                    verify_previews(profile, process, current[0], sandbox_unavailable=sandbox_unavailable)
                elif current != original:
                    raise RuntimeError("The terminal changed after reopening the AppImage")
                command = f'test -z "$JAM_HOST_GTK_PATH$APPDIR" && test -r "$JAM_SKILL_PATH" && printf "appimage-%d\\n" "$(({20 + i} * 2))"\r'
                profile.call("pane", "send", "--pane", current[0], "--text", command)
                wait_for(process, "shell output and the installed skill", lambda:
                         f"appimage-{(20 + i) * 2}" in profile.capture(current[0]).splitlines())
            finally:
                if process.poll() is None:
                    if fuse:
                        process.terminate()
                    else:
                        # Extract-and-run keeps the AppImage runtime as the parent of GTK.
                        os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=10)
    finally:
        profile.stop()
        if fuse:
            # The FUSE helper releases its private mount after the GUI exits.
            deadline = time.monotonic() + 10
            while any(profile.temporary.glob(".mount_*")):
                if time.monotonic() > deadline:
                    raise TimeoutError("AppImage mount remained after exit")
                time.sleep(0.1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--fuse", action="store_true", help="use the normal AppImage mount")
    parser.add_argument("--sandbox-unavailable", action="store_true", help="expect raw Markdown on a sandbox-restricted host")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="jam-appimage-") as tmp:
        exercise(args.image.resolve(), Path(tmp).resolve(), fuse=args.fuse, sandbox_unavailable=args.sandbox_unavailable)
    print("Packaged file previews passed and the terminal session survived relaunch.")
