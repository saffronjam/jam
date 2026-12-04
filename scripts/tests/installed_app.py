#!/usr/bin/env python3
"""Exercise the actual release ZIP in a private desktop profile using Command Line Tools."""

import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'e2e'))
from jam_e2e.profile import Profile


@contextmanager
def client(app, profile):
    process = subprocess.Popen([app / 'Contents/MacOS/Jam', '--directory', profile.repo],
                               env=profile.env)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def wait_for(process, description, read):
    deadline = time.monotonic() + 20
    while process.poll() is None:
        value = read()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise TimeoutError(f'Timed out waiting for {description}')
        time.sleep(0.1)
    raise RuntimeError(f'Jam exited with {process.returncode} while waiting for {description}')


def exercise(archive, root):
    subprocess.run(['ditto', '-xk', archive, root], check=True)
    app = root / 'Jam.app'
    subprocess.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
    subprocess.run([sys.executable, ROOT / 'scripts/e2e/verify_remote_builds.py', app], check=True)
    observer = root / 'inspect-window'
    subprocess.run(['xcrun', 'swiftc', Path(__file__).with_name('visible_window.swift'), '-o', observer],
                   check=True)
    profile = Profile(root, app / 'Contents/Resources/bin/jam', app / 'Contents/MacOS/jamd')
    receipt = profile.socket.parent / 'release.json'

    def session():
        if not profile.socket.is_socket() or not receipt.is_file():
            return None
        state = profile.layout()
        for workspace in state['workspaces']:
            if Path(workspace['path']).resolve() == profile.repo:
                for pane in state['panes']:
                    if pane['id'] != workspace.get('active_pane') or pane['exited']:
                        continue
                    if generation := pane.get('session_generation'):
                        return (json.loads(receipt.read_text())['pid'], pane['id'], generation)
        return None

    try:
        for launch in range(2):
            with client(app, profile) as process:
                subprocess.run([observer, str(process.pid)], check=True, timeout=25)
                current = wait_for(process, 'a live terminal in the launch directory', session)
                if launch == 0:
                    original = current
                elif current != original:
                    raise RuntimeError(f'Relaunch changed daemon, pane or PTY generation: {original} -> {current}')

                # Neither the expected output nor the directory is in the input echoed by the PTY.
                number = 721 + launch
                command = f'''printf 'release-%d %s\\n' "$(({number} * 2))" "$PWD"\r'''
                profile.call('pane', 'send', '--pane', current[1], '--text', command)
                expected = f'release-{number * 2} {profile.repo}'
                wait_for(process, 'shell output from the requested directory',
                         lambda: expected in profile.capture(current[1]).splitlines())
    finally:
        try:
            profile.stop()
        finally:
            profile.release_native_home()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('zip', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='jam-app-', dir='/tmp') as tmp:
        exercise(args.zip.resolve(), Path(tmp).resolve())
    print('Shipped app opened a window, executed terminal input, and retained its session after relaunch.')
