"""Drive a real held drag and measure the sidebar rows it displaces."""
import json
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event

from PIL import ImageChops

from measure_terminal import Atspi, GLib, INPUT, wait


def check_reorder(desktop, find_rows, origin, cli, output, reduced_motion):
    dx, dy = origin
    rows = {row.get_name(): row for row in find_rows()}
    source, neighbour = "Maple", "Birch"
    fixed = ["Local", "project", "Offline fixture"]

    def rect(name):
        return rows[name].get_extents(Atspi.CoordType.WINDOW)

    initial = {name: rect(name) for name in [source, neighbour, *fixed]}
    start = initial[source]
    pointer_x = dx + start.x + start.width // 2
    # Grab near the top. Swift moves the block when its centre crosses a sibling.
    pointer_y = dy + start.y + 8
    threshold = initial[neighbour].y - start.y

    def move(offset, x=pointer_x):
        desktop.move_to(x, pointer_y + offset)

    def button(pressed):
        desktop.call(INPUT, desktop.remote, ".Session", "NotifyPointerButton",
                     GLib.Variant("(ib)", (0x110, pressed)))

    def sample(duration):
        points = []
        until = time.monotonic() + duration
        while time.monotonic() < until:
            for name in fixed:
                r = rect(name)
                assert (r.y, r.height) == (initial[name].y, initial[name].height), (name, r.y)
            a, b = rect(source), rect(neighbour)
            assert (a.height, b.height) == (start.height, initial[neighbour].height)
            points.append((a.y, b.y))
            time.sleep(.004)
        return points

    def order():
        return [w["name"] for w in cli("workspace", "list")["State"]["workspaces"]]

    original = order()
    move(0)
    # Capture composited pixels as well as accessible geometry. A heading could
    # fade or flicker while its accessibility bounds remain stationary.
    last = initial[fixed[-1]]
    crop = (dx + start.x, dy + initial["Local"].y, dx + start.x + start.width,
            dy + last.y + last.height + 8)
    stop = Event()
    frames = []

    def record():
        while not stop.is_set():
            frame = desktop.frame()
            if frame:
                stamp, image = frame
                frames.append((stamp, image.crop(crop)))

    with ThreadPoolExecutor(max_workers=1) as worker:
        recording = worker.submit(record)
        try:
            # A pointer move requests a fresh capture even on an idle desktop.
            desktop.move_to(pointer_x + 1, pointer_y)
            wait(lambda: frames, "initial sidebar frame")
            button(True)
            try:
                move(threshold + 7)
                points = sample(.32)
                assert points[-1] == (initial[neighbour].y, start.y), points
                mids = {y for y, _ in points if start.y + 1 < y < initial[neighbour].y - 1}
                assert (not mids if reduced_motion else len(mids) >= 2), points
                assert order() == original
                # Small hand movement inside the midpoint's dead band must keep the slot.
                move(threshold - 1)
                assert all(p == points[-1] for p in sample(.25))
                # The empty space to the right of Maple should have one continuous drag fill.
                held = frames[-1][1]
                y = points[-1][0] - initial["Local"].y + start.height // 2
                fill = held.crop((held.width - 64, y, held.width - 12, y + 1))
                assert all(hi - lo <= 2 for lo, hi in fill.getextrema()), fill.getextrema()
                # Reverse while a move is still running, then cancel outside the sidebar.
                move(0)
                sample(.06)
                move(threshold + 8)
                sample(.06)
                move(threshold + 8, dx + start.x + start.width + 40)
            finally:
                button(False)
        finally:
            stop.set()
            recording.result()
    for name in ("Local", "Offline fixture"):
        row = initial[name]
        # Only the name and icon. A live connection status can change on its own.
        text_bottom = dy + row.y + row.height - crop[1] + 4
        area = (4, text_bottom - 20, 108, text_bottom)
        reference = frames[0][1].crop(area)
        for _, image in frames[1:]:
            diff = ImageChops.difference(reference, image.crop(area))
            if diff.getbbox():
                frames[0][1].save(output / "reorder-reference.png")
                image.save(output / "reorder-difference.png")
                raise AssertionError((name, area, diff.getbbox(), diff.getextrema()))
    if not reduced_motion:
        durations = [max(10, (b[0] - a[0]) // 1_000_000) for a, b in zip(frames, frames[1:])]
        frames[0][1].save(output / "worktree-reorder.gif", save_all=True,
                          append_images=[img for _, img in frames[1:]], loop=0,
                          duration=durations + [350])
    assert sample(.30)[-1] == (start.y, initial[neighbour].y)
    assert order() == original

    move(0)
    button(True)
    try:
        move(threshold + 7)
        sample(.05)
    finally:
        button(False)
    assert sample(.30)[-1] == points[-1]
    wait(lambda: order().index(neighbour) < order().index(source), "persisted worktree insertion")
    (output / "worktree-reorder.json").write_text(json.dumps({
        "stationary_rows": {name: initial[name].y for name in fixed},
        "held_positions": list(dict.fromkeys(points)),
    }, indent=2) + "\n")


def check_workspace_group_drag(desktop, find_rows, origin, cli):
    dx, dy = origin
    rows = {row.get_name(): row for row in find_rows()}
    def y(name):
        return rows[name].get_extents(Atspi.CoordType.WINDOW).y

    children = ["Birch", "Maple", "cedar"]
    offsets = {name: y(name) - y("project") for name in children}
    headings = {name: y(name) for name in ["Local", "Offline fixture"]}
    home = rows["~"].get_extents(Atspi.CoordType.WINDOW)
    source = rows["project"].get_extents(Atspi.CoordType.WINDOW)
    x = dx + source.x + source.width // 2
    desktop.move_to(x, dy + source.y + 8)
    def button(pressed):
        desktop.call(INPUT, desktop.remote, ".Session", "NotifyPointerButton",
                     GLib.Variant("(ib)", (0x110, pressed)))
    button(True)
    try:
        desktop.move_to(x, dy + home.y + home.height - 2)
        until = time.monotonic() + .35
        while time.monotonic() < until:
            assert all(y(name) == top for name, top in headings.items())
            time.sleep(.005)
        assert y("~") == source.y
        assert all(y(name) - y("project") == offset for name, offset in offsets.items())
    finally:
        button(False)
    wait(lambda: cli("workspace", "list")["State"]["workspaces"][0]["path"] == str(Path.home()),
         "persisted workspace group insertion")
