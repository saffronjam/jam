"""Verify physical typing and a Wayland paste while local layout notifications accumulate."""
from contextlib import ExitStack
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from measure_terminal import Atspi, Desktop, close, wait, widgets


def main(bindir, output):
    project = Path.home() / "project"
    layout = Path(os.environ["JAM_STATE_DIR"]) / "layout.json"
    socket = Path(os.environ["JAM_SOCKET"])
    if layout.exists() or socket.exists():
        raise RuntimeError("Run --input-queue in the private measure-terminal desktop")
    (project / "observer.py").write_text(
        "import os, tty\n"
        "tty.setraw(0)\n"
        "with open('received', 'wb', buffering=0) as output:\n"
        "    while chunk := os.read(0, 4096): output.write(chunk)\n")

    with ExitStack() as cleanup:
        log = cleanup.enter_context((output / "client.log").open("w"))
        desktop = Desktop(cleanup, output)
        daemon = subprocess.Popen([bindir / "jamd"], stdout=log, stderr=log)
        cleanup.callback(close, daemon)
        wait(socket.is_socket, "the private daemon")
        app = subprocess.Popen([bindir / "Jam", "--directory", project], stdout=log, stderr=log)
        cleanup.callback(close, app)
        wait(lambda: any(w.get_name() == "Terminal" for w in widgets(app.pid)), "terminal")
        desktop.move_to(760, 420)
        time.sleep(.15)
        desktop.click()
        desktop.key(0xffe1)
        wait(lambda: any(w.get_name() == "Terminal" and w.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for w in widgets(app.pid)), "terminal focus")
        received = project / "received"
        desktop.type_command("python3 observer.py")
        wait(received.exists, "the PTY byte observer")
        desktop.key(ord("a"))
        wait(lambda: received.read_bytes() == b"a", "first keystroke")
        clipboard = subprocess.Popen(["wl-copy", "--foreground", "paste"], stdout=log, stderr=log)
        cleanup.callback(close, clipboard)
        wait(lambda: subprocess.run(["wl-paste", "-n"], capture_output=True, timeout=2).stdout == b"paste",
             "the clipboard selection")

        daemon.send_signal(signal.SIGSTOP)
        try:
            # jamd saves layout.json with an atomic rename. Repeated title changes
            # can enqueue its file notifications while an earlier State read stalls.
            snapshot = layout.read_bytes()
            temporary = layout.with_name("probe.tmp")
            for _ in range(1600):
                temporary.write_bytes(snapshot)
                temporary.replace(layout)
                time.sleep(.0014)
            desktop.key(ord("b"))
            desktop.chord(29, 42, 47)  # Ctrl+Shift+V
            desktop.key(ord("c"))
            desktop.key(0xff0d)  # Return
        finally:
            daemon.send_signal(signal.SIGCONT)
        wait(lambda: received.read_bytes() == b"abpastec\r", "all bytes in order")
        assert "sending on a full channel" not in (output / "client.log").read_text()


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
