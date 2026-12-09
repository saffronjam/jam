"""Drive word and scrollback selection through the real GTK terminal on a private Wayland seat."""
from contextlib import ExitStack
import os
from pathlib import Path
import subprocess
import sys
import time

from measure_terminal import Atspi, Desktop, GLib, INPUT, close, wait, widgets

PINK = (239, 29, 115)
LEFT = 0x110


def row_text(index):
    return f"ROW{index:03d} alpha heights omega"


def check_app(desktop, bindir, project, output, automatic):
    config = Path.home() / ".config/jam/config.toml"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text(f"copy_on_select = {str(automatic).lower()}\n")
    with ExitStack() as cleanup:
        log = cleanup.enter_context((output / "client.log").open("a"))
        app = subprocess.Popen([bindir / "Jam", "--directory", project], stdout=log, stderr=log)
        cleanup.callback(close, app)
        terminal = wait(lambda: next((w for w in widgets(app.pid) if w.get_name() == "Terminal"
                                      and w.get_state_set().contains(Atspi.StateType.SHOWING)), None), "terminal")
        desktop.move_to(760, 420)
        time.sleep(.15)
        desktop.click()
        desktop.type_command("sh words")
        _, (x, y), frame = desktop.observe(PINK)
        while x and frame.getpixel((x - 1, y)) == PINK:
            x -= 1
        while y and frame.getpixel((x, y - 1)) == PINK:
            y -= 1
        bounds = terminal.get_extents(Atspi.CoordType.WINDOW)
        rows = bounds.height // 19  # The private desktop runs at 1x.

        def cell(column, row):
            desktop.move_to(x + 8 * column + 4, y + 19 * row + 9)
            time.sleep(.045)

        def clipboard():
            return subprocess.check_output(["wl-paste", "-n"], timeout=3).decode()

        def sentinel():
            owner = subprocess.Popen(["wl-copy", "--foreground", "sentinel"], stdout=log, stderr=log)
            cleanup.callback(close, owner)
            wait(lambda: subprocess.run(["wl-paste", "-n"], capture_output=True, timeout=3).stdout
                 == b"sentinel", "private clipboard owner")

        def double_click(shift=False):
            # Clear any previous selection and place the clipboard marker before each gesture.
            cell(17, 0)
            desktop.click()
            time.sleep(.55)
            cell(8, 0)
            sentinel()
            def shift_key(down):
                desktop.call(INPUT, desktop.remote, ".Session", "NotifyKeyboardKeycode",
                             GLib.Variant("(ub)", (42, down)))
            if shift:
                shift_key(True)
            desktop.click()
            time.sleep(.10)
            desktop.click()
            if shift:
                shift_key(False)
            cell(8, 2)
            def highlighted():
                sample = desktop.frame()
                if sample is None:
                    return False
                image = sample[1]
                # Sample the background above the glyphs. The word uses columns 6–12.
                return all((image.getpixel((x + 8 * col + 1, y + 1)) != PINK) == (6 <= col <= 12)
                           for col in range(5, 14))
            wait(highlighted, "whole word highlighted after release")
            assert clipboard() == ("heights" if automatic else "sentinel")
            sentinel()
            desktop.chord(29, 42, 46)
            wait(lambda: clipboard() == "heights", "explicit Copy of highlighted word")

        double_click()
        events = project / "mouse-events"
        events.unlink(missing_ok=True)
        desktop.type_command("python3 mouse.py")
        wait(events.exists, "application mouse reporting")
        double_click()
        # The clearing click at column 17 and the two clicks on the word all reach the PTY.
        def pair(column):
            return f"\x1b[<0;{column};1M\x1b[<0;{column};1m".encode()
        reports = pair(18) + 2 * pair(9)
        assert events.read_bytes() == reports
        double_click(shift=True)
        assert events.read_bytes() == reports + pair(18)
        desktop.key(ord("q"))
        if not automatic:
            return

        desktop.type_command("bash history")
        def top():
            lines = Atspi.Text.get_text(terminal, 0, -1).splitlines()
            return int(lines[0][3:6]) if lines and lines[0].startswith("ROW") else None
        wait(lambda: top() and "ROW180" in Atspi.Text.get_text(terminal, 0, -1), "numbered history")

        def wheel(steps):
            for _ in range(abs(steps)):
                desktop.call(INPUT, desktop.remote, ".Session", "NotifyPointerAxisDiscrete",
                             GLib.Variant("(ui)", (0, 1 if steps > 0 else -1)))
                time.sleep(.03)

        for direction in [-1, 1]:
            start = top()
            anchor = start + 7
            cell(0, 7)
            desktop.pointer_button(LEFT, True)
            cell(5, 8)
            wheel(15 * direction)
            wait(lambda: (top() - start) * direction == 45, "wheel crossed the viewport")
            end = top() + 8
            desktop.pointer_button(LEFT, False)
            numbers = range(min(anchor, end), max(anchor, end) + 1)
            expected = [row_text(n) for n in numbers]
            if direction < 0:
                expected[0], expected[-1] = expected[0][5:], "R"
            else:
                expected[-1] = expected[-1][:6]
            wait(lambda: clipboard() == "\n".join(expected), "exact stationary-pointer wheel selection")

        wheel(-15)
        wait(lambda: top() == start, "history available above and below")
        for direction, edge in [(-1, -1), (1, rows + 1)]:
            start = top()
            cell(0, 8)
            desktop.pointer_button(LEFT, True)
            cell(0, edge)
            wait(lambda: (top() - start) * direction >= 4, "repeated edge scroll")
            desktop.pointer_button(LEFT, False)
            time.sleep(.2)
            stopped = top()
            time.sleep(.25)
            assert top() == stopped, "edge scroll continued after release"
            low, high = sorted([start + 8, stopped if direction < 0 else stopped + rows - 1])
            expected = [row_text(n) for n in range(low, high)] + ["R"]
            assert clipboard() == "\n".join(expected)


def main(bindir, output):
    project = Path.home() / "project"
    socket = Path(os.environ["JAM_SOCKET"])
    if socket.exists() or (Path(os.environ["JAM_STATE_DIR"]) / "layout.json").exists():
        raise RuntimeError("Run --selection on the private measure-terminal desktop")
    (project / "words").write_text(r"printf '\033[2J\033[H\033[48;2;239;29;115malpha heights omega             \033[0m\n'" + "\n")
    (project / "history").write_text("for ((i=1;i<=180;i++)); do printf 'ROW%03d alpha heights omega\\n' \"$i\"; done\n")
    (project / "mouse.py").write_text(
        "import os, termios, tty\n"
        "old = termios.tcgetattr(0)\n"
        "tty.setraw(0)\n"
        "try:\n"
        " os.write(1, b'\\x1b[2J\\x1b[H\\x1b[48;2;239;29;115malpha heights omega             \\x1b[0m\\x1b[?1000h\\x1b[?1006h')\n"
        " with open('mouse-events', 'wb', buffering=0) as out:\n"
        "  while (data := os.read(0, 256)) != b'q': out.write(data)\n"
        "finally:\n"
        " os.write(1, b'\\x1b[?1000l\\x1b[?1006l')\n"
        " termios.tcsetattr(0, termios.TCSANOW, old)\n")
    with ExitStack() as cleanup:
        desktop = Desktop(cleanup, output)
        desktop.chord(42)
        log = cleanup.enter_context((output / "daemon.log").open("w"))
        daemon = subprocess.Popen([bindir / "jamd"], stdout=log, stderr=log)
        cleanup.callback(close, daemon)
        wait(socket.is_socket, "private daemon")
        for automatic in (True, False):
            check_app(desktop, bindir, project, output, automatic)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
