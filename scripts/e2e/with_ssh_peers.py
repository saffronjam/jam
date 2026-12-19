#!/usr/bin/env python3
"""Run the isolated Wayland desktop with access to disposable Linux peers."""
import json
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'e2e'))
from fixtures.ssh_service import container


def terminate(signum, _frame):
    # Unwind the active guest lease and the desktop process on cancellation.
    raise SystemExit(128 + signum)


def main():
    signal.signal(signal.SIGTERM, terminate)
    engine = shutil.which('podman')
    if not engine:
        raise RuntimeError("Install rootless Podman to run SSH tests")
    # Resolve the prepared image once. Every case gets a fresh container
    # even if another local checkout rebuilds the tag during this run.
    image = subprocess.check_output(
        [engine, 'image', 'inspect', '--format', '{{.Id}}', 'localhost/jam-check-ssh'],
        text=True,
    ).strip()
    with tempfile.TemporaryDirectory(prefix='jam-peer-', dir='/tmp') as folder:
        path = str(Path(folder) / 'peer.sock')
        with socket.socket(socket.AF_UNIX) as listener:
            listener.bind(path)
            listener.listen(1)
            listener.settimeout(.2)
            # The only socket mounted into the desktop implements one fixed
            # operation. No Podman socket, host mounts or shell commands.
            args = [arg.replace('{peer}', path) for arg in sys.argv[1:]]
            with subprocess.Popen(args) as runner:
                try:
                    while runner.poll() is None:
                        try:
                            connection, _ = listener.accept()
                        except TimeoutError:
                            continue
                        with connection, connection.makefile('rb') as stream:
                            connection.settimeout(5)
                            key = stream.readline(256).decode().strip()
                            with container(engine, image, key) as peer:
                                connection.sendall(json.dumps(peer).encode() + b'\n')
                                connection.settimeout(600)
                                if stream.read(1):
                                    raise ValueError("Unexpected peer request")
                            connection.sendall(b'done\n')
                    return runner.returncode
                finally:
                    if runner.poll() is None:
                        runner.terminate()


if __name__ == '__main__':
    sys.exit(main())
