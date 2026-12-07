"""Measure the installed GTK terminal through a private Mutter desktop and its rendered output."""
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time
from contextlib import ExitStack

import gi
from PIL import Image

gi.require_version("Gst", "1.0")
gi.require_version("GstApp", "1.0")
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib, Gst, GstApp  # noqa: F401

CAST = "org.gnome.Mutter.ScreenCast"
INPUT = "org.gnome.Mutter.RemoteDesktop"
PINK = (239, 29, 115)
BLUE = (19, 168, 221)
SAMPLES = 80


def wait(read, description, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = read()
        if value:
            return value
        time.sleep(.025)
    raise RuntimeError(f"Timed out waiting for {description}")


class Desktop:
    def __init__(self, cleanup, output):
        self.output = output
        Gst.init(None)
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.remote = self.call(INPUT, "/org/gnome/Mutter/RemoteDesktop", "", "CreateSession")[0]
        session_id = self.bus.call_sync(
            INPUT, self.remote, "org.freedesktop.DBus.Properties", "Get",
            GLib.Variant("(ss)", (INPUT + ".Session", "SessionId")), None,
            Gio.DBusCallFlags.NONE, 5000, None).unpack()[0]
        cast = self.call(CAST, "/org/gnome/Mutter/ScreenCast", "", "CreateSession",
                         GLib.Variant("(a{sv})", ({"remote-desktop-session-id":
                                                   GLib.Variant("s", session_id)},)))[0]
        self.stream = self.call(CAST, cast, ".Session", "RecordMonitor",
                                GLib.Variant("(sa{sv})", ("Meta-0", {"cursor-mode":
                                                                    GLib.Variant("u", 1)})))[0]
        nodes = []

        def on_node(_bus, _sender, _path, _interface, _signal, value, *_):
            nodes.append(value.unpack()[0])

        sub = self.bus.signal_subscribe(CAST, CAST + ".Stream", "PipeWireStreamAdded", self.stream,
                                        None, Gio.DBusSignalFlags.NONE, on_node)
        cleanup.callback(self.bus.signal_unsubscribe, sub)
        self.call(INPUT, self.remote, ".Session", "Start")
        cleanup.callback(self.call, INPUT, self.remote, ".Session", "Stop")

        def node_id():
            GLib.MainContext.default().iteration(False)
            return nodes and nodes[0]

        node = wait(node_id, "the compositor capture node")
        self.pipe = Gst.parse_launch(
            f"pipewiresrc path={node} ! glupload ! glcolorconvert ! gldownload ! "
            "videoconvert ! video/x-raw,format=RGB ! appsink name=sink sync=false "
            "max-buffers=1 drop=true")
        self.sink = self.pipe.get_by_name("sink")
        self.pipe.set_state(Gst.State.PLAYING)
        cleanup.callback(self.pipe.set_state, Gst.State.NULL)
        # Mutter adds a pointer to a headless seat on first use. Advertise it
        # before GTK binds the seat so the first measured click has a target.
        self.move_to(1, 1)

    def call(self, service, path, interface, method, arguments=None):
        return self.bus.call_sync(service, path, service + interface, method, arguments, None,
                                  Gio.DBusCallFlags.NONE, 5000, None).unpack()

    def key(self, symbol):
        for down in (True, False):
            self.call(INPUT, self.remote, ".Session", "NotifyKeyboardKeysym",
                      GLib.Variant("(ub)", (symbol, down)))

    def chord(self, *codes):
        for sequence, down in ((codes, True), (reversed(codes), False)):
            for code in sequence:
                self.call(INPUT, self.remote, ".Session", "NotifyKeyboardKeycode",
                          GLib.Variant("(ub)", (code, down)))

    def move_to(self, x, y):
        self.call(INPUT, self.remote, ".Session", "NotifyPointerMotionAbsolute",
                  GLib.Variant("(sdd)", (self.stream, x, y)))

    def pointer_button(self, button, down):
        self.call(INPUT, self.remote, ".Session", "NotifyPointerButton",
                  GLib.Variant("(ib)", (button, down)))

    def click(self, button=0x110):
        for down in (True, False):
            self.pointer_button(button, down)

    def type_command(self, command):
        for char in command:
            self.key(ord(char))
        self.key(0xff0d)

    def frame(self, timeout_ms=1000):
        sample = self.sink.try_pull_sample(timeout_ms * Gst.MSECOND)
        if sample is None:
            error = self.pipe.get_bus().pop_filtered(Gst.MessageType.ERROR)
            if error:
                raise RuntimeError(str(error.parse_error()))
            return None
        received = time.perf_counter_ns()
        caps = sample.get_caps().get_structure(0)
        w, h = caps.get_value("width"), caps.get_value("height")
        buf = sample.get_buffer()
        image = Image.frombytes("RGB", (w, h), buf.extract_dup(0, buf.get_size()),
                                "raw", "RGB", (w * 3 + 3) & ~3)
        return received, image

    def observe(self, color, coordinate=None):
        last_image = None
        def matches():
            nonlocal last_image
            frame = self.frame()
            if frame is None:
                return
            received, image = frame
            last_image = image
            points = [coordinate] if coordinate else (
                (x, y) for y in range(10, image.height, 10) for x in range(10, image.width, 10))
            for point in points:
                if max(abs(a-b) for a, b in zip(image.getpixel(point), color)) < 7:
                    return received, point, image

        # Poll frames continuously. Pacing this loop with a timer inflates latency.
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            result = matches()
            if result:
                return result
        if last_image is not None:
            last_image.save(self.output / "color-failure.png")
        raise RuntimeError(f"Compositor never displayed {color} at {coordinate}")


def summarize(samples):
    ordered = sorted(samples)
    return {**{f"p{p}": round(ordered[math.ceil(p * len(ordered) / 100) - 1], 3)
               for p in (50, 95, 99)}, "samples_ms": samples}


def run_series(desktop, prepare):
    samples = []
    point = None
    for i in range(SAMPLES + 6):
        action, color = prepare(i % 2 == 0)
        start = time.perf_counter_ns()
        action()
        received, point, _ = desktop.observe(color, point)
        if i >= 6:
            samples.append((received - start) / 1e6)
    return summarize(samples)


def process_sample(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return ((int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"),
            int(fields[21]) * os.sysconf("SC_PAGE_SIZE"))


def idle(pid):
    before, _ = process_sample(pid)
    start = time.monotonic()
    time.sleep(5)
    after, rss = process_sample(pid)
    return {"cpu_fraction_one_core": (after-before) / (time.monotonic()-start), "rss_bytes": rss}


def widgets(pid):
    desktop = Atspi.get_desktop(0)
    roots = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
    pending = [root for root in roots if root and root.get_process_id() == pid]
    while pending:
        node = pending.pop()
        yield node
        pending.extend(child for i in range(node.get_child_count())
                       if (child := node.get_child_at_index(i)) is not None)


def find_tab(pid, name):
    def find():
        return next((n for n in widgets(pid) if n.get_role() == Atspi.Role.PUSH_BUTTON
                     and n.get_name() == name and n.get_state_set().contains(Atspi.StateType.SHOWING)), None)
    return wait(find, f"the {name} tab button")


def close(process):
    process.terminate()
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def main(bindir, output):
    project = Path.home() / "project"
    (project / "colors.py").write_text(
        "import os, sys, tty\n"
        "from pathlib import Path\n"
        "tty.setcbreak(0)\n"
        "Path(sys.argv[1]).touch()\n"
        "while True:\n"
        "    key = os.read(0, 1)\n"
        "    color = '239;29;115' if key == b'a' else '19;168;221'\n"
        "    print('\\033[2J\\033[H\\033[48;2;' + color + 'm' + (' ' * 30 + '\\r\\n') * 6 "
        "+ '\\033[0m', end='', flush=True)\n")

    def cli(*args):
        return json.loads(subprocess.check_output([bindir / "jam", "--json", *args],
                                                  stderr=subprocess.DEVNULL, timeout=10))

    def state():
        return cli("workspace", "list")["State"]

    def snapshot(name):
        received = wait(desktop.frame, "a current desktop frame")
        received[1].save(output / name)

    def start_colors(marker):
        wait(lambda: any(n.get_role() == Atspi.Role.TEXT and n.get_name() == "Terminal" and
                         n.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for n in widgets(app.pid)), "focused terminal")
        desktop.type_command(f"python3 colors.py {marker}")
        try:
            wait((project / marker).exists, "terminal delivery of " + marker)
        except RuntimeError:
            for pane in state()["panes"]:
                capture = cli("pane", "capture", "--pane", pane["id"])
                (output / (pane["id"] + ".txt")).write_text(capture["Capture"])
            snapshot("input-failure.png")
            raise

    with ExitStack() as cleanup:
        compositor = os.environ.get("JAM_BENCHMARK_KWIN")
        if compositor:
            kwin_log = cleanup.enter_context((output / "kwin.log").open("w"))
            name = "jam-kwin"
            nested = subprocess.Popen(
                [compositor, "--no-lockscreen", "--wayland-display", os.environ["WAYLAND_DISPLAY"],
                 "--socket", name, "--width", "1280", "--height", "800"],
                stdout=kwin_log, stderr=kwin_log)
            cleanup.callback(close, nested)
            socket = Path(os.environ["XDG_RUNTIME_DIR"]) / name
            wait(socket.is_socket, "the private KWin Wayland socket")
            os.environ["WAYLAND_DISPLAY"] = name
        desktop = Desktop(cleanup, output)
        log = cleanup.enter_context((output / "client.log").open("w"))
        app = subprocess.Popen([bindir / "Jam", "--directory", project], stdout=log, stderr=log)
        cleanup.callback(subprocess.run, [bindir / "jam", "daemon", "stop"],
                         capture_output=True, timeout=10)
        cleanup.callback(close, app)
        wait(lambda: (Path(os.environ["JAM_SOCKET"]).is_socket() and state()["panes"]), "live PTY")
        find_tab(app.pid, "Tab 1")
        desktop.key(0xffe1)
        start_colors("first")
        results = {"key_to_composited_color_ms": run_series(
            desktop, lambda first: (lambda: desktop.key(ord("a" if first else "b")), PINK if first else BLUE))}
        results["one_idle_pane"] = idle(app.pid)
        # Leave tab one blue and tab two pink so the compositor proves each completed switch.
        desktop.chord(29, 42, 20)
        find_tab(app.pid, "Tab 2")
        start_colors("second")
        desktop.key(ord("a"))
        _, (x, y), image = desktop.observe(PINK)
        # Wayland reports widget coordinates relative to their native window.
        # The solid rectangle starts at terminal cell (0, 0), giving the
        # window's origin in the compositor capture even on a nested desktop.
        color = image.getpixel((x, y))
        while x and image.getpixel((x-1, y)) == color:
            x -= 1
        while y and image.getpixel((x, y-1)) == color:
            y -= 1
        terminal = next(n for n in widgets(app.pid) if n.get_role() == Atspi.Role.TEXT and n.get_name() == "Terminal"
                        and n.get_state_set().contains(Atspi.StateType.SHOWING))
        bounds = terminal.get_extents(Atspi.CoordType.WINDOW)
        origin = x - bounds.x, y - bounds.y

        def tab(first):
            node = find_tab(app.pid, "Tab 1" if first else "Tab 2")
            rect = node.get_extents(Atspi.CoordType.WINDOW)
            desktop.move_to(origin[0] + rect.x + rect.width / 2,
                            origin[1] + rect.y + rect.height / 2)
            # Let the compositor deliver the pointer enter before timing its click.
            time.sleep(.04)
            return desktop.click, BLUE if first else PINK

        results["warm_tab_click_to_composited_color_ms"] = run_series(desktop, tab)
        (output / "measurements.json").write_text(json.dumps(results, indent=2) + "\n")
        desktop.chord(29, 46)
        desktop.type_command("clear")
        desktop.type_command("uname -sm")
        time.sleep(.3)
        snapshot("terminal.png")

        before = state()
        first = next(t for t in before["workspaces"][0]["tabs"] if t["name"] == "Tab 2")["root"]["Leaf"]
        panes = [first]
        for direction in ("right", "down", "right", "down"):
            for pane in tuple(panes):
                known = {p["id"] for p in state()["panes"]}
                cli("pane", "split", "--direction", direction, "--pane", pane)
                new = wait(lambda: {p["id"] for p in state()["panes"]} - known, "new split")
                assert len(new) == 1
                panes.extend(new)
        wait(lambda: sum(n.get_role() == Atspi.Role.TEXT and
                         n.get_state_set().contains(Atspi.StateType.SHOWING) and
                         n.get_role() == Atspi.Role.TEXT and n.get_name() == "Terminal" for n in widgets(app.pid)) == 16,
             "sixteen visible native terminals")
        results["sixteen_idle_panes"] = idle(app.pid)
        snapshot("sixteen-panes.png")
        files = set()
        for fd in Path(f"/proc/{app.pid}/fd").iterdir():
            try:
                files.add(os.readlink(fd))
            except FileNotFoundError:
                pass
        results["gpu_devices"] = sorted(f for f in files if f.startswith(("/dev/nvidia", "/dev/dri/")))
        results["output_pixels"] = [1280, 800]
        (output / "measurements.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
