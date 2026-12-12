"""Exercise sidebar tree guides and pane collapse on an isolated GNOME Wayland display."""
import json
import os
import signal
import socket
import struct
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
from pathlib import Path
import subprocess
import sys
import time

from tab_motion import check_tabs, check_divider, check_tab_strip
from hover_feedback import check_context_hover, check_machines, check_pane_hover, check_progress_hover
from inline_rename import check_rename
from settings_layout import check_settings
from sidebar_reorder import check_reorder, check_workspace_group_drag
from measure_terminal import Atspi, Desktop, GLib, close, wait, widgets
from toast_feedback import check_toasts
from PIL import ImageChops


def main(bindir, output):
    reduced_motion = os.environ.get("JAM_CHECK_REDUCED_MOTION") == "1"
    preferences = Path(__file__).with_name("preferences.py")
    actual = json.loads(subprocess.check_output([sys.executable, preferences]))
    assert actual["reduced_motion"] == reduced_motion, actual
    config = Path.home() / ".config/jam/config.toml"
    config.parent.mkdir(parents=True, exist_ok=True)
    scheme = "light" if reduced_motion else "dark"
    config.write_text(f'appearance = "{scheme}"\nclose_empty_tabs = false\nclose_empty_workspaces = false\n')
    project = Path.home() / "project"
    subprocess.run(["git", "init", "-q", "-b", "main", project], check=True)
    subprocess.run(["git", "-C", project, "-c", "user.name=Fixture", "-c",
                    "user.email=fixture@example.invalid", "commit", "-q", "--allow-empty",
                    "-m", "Fixture"], check=True)

    def cli(*args):
        result = json.loads(subprocess.check_output([bindir / "jam", "--json", *args], timeout=10))
        assert "Error" not in result and "error" not in result, result
        return result

    with ExitStack() as cleanup:
        desktop = Desktop(cleanup, output)
        desktop.chord(42)  # Register the headless keyboard before GTK binds the seat.
        log = cleanup.enter_context((output / "client.log").open("w"))
        provider = Path.home() / "tools" / "codex"
        provider.parent.mkdir()
        provider.symlink_to("/usr/bin/true")
        daemon_link = provider.parent / "jamd"
        app_env = {**os.environ, "PATH": f"{provider.parent}:{os.environ['PATH']}",
                   "JAM_DAEMON": str(daemon_link)}
        app = subprocess.Popen([bindir / "Jam", "--directory", project], stdout=log, stderr=log, env=app_env)
        cleanup.callback(subprocess.run, [bindir / "jam", "daemon", "stop"], capture_output=True)
        cleanup.callback(close, app)

        def showing(role, name=None):
            def snapshot():
                try:
                    found = [w for w in widgets(app.pid) if w.get_role() == role
                             and (name is None or w.get_name() == name)
                             and w.get_state_set().contains(Atspi.StateType.SHOWING)]
                    return (found,)  # An empty, consistent snapshot is valid.
                except GLib.Error as error:
                    if not error.message.startswith(("Object does not exist at path",
                                                     "No such interface “org.a11y.atspi.Accessible” on object at path")):
                        raise
                    # GTK may retire a row between enumeration and inspection.
                    return None
            return wait(snapshot, "consistent accessibility tree")[0]

        def rect(widget):
            return widget.get_extents(Atspi.CoordType.WINDOW)

        def row_names():
            rows = sorted(showing(Atspi.Role.LIST_ITEM), key=lambda row: rect(row).y)
            return [row.get_name() for row in rows]

        check_toasts(desktop, showing, rect, daemon_link, bindir / "jamd")
        workspace = cli("workspace", "list")["State"]["workspaces"][0]["id"]
        for branch in ("Maple", "Birch"):
            cli("worktree", "create", "--workspace", workspace, "--branch", branch,
                "--path", str(Path.home() / branch))
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "Birch"), "both child worktrees")
        time.sleep(.28)
        desktop.move_to(2, 2)
        image = wait(desktop.frame, "worktree screenshot")[1]
        image.save(output / "worktree-connectors.png")
        window = rect(showing(Atspi.Role.FRAME)[0])
        dx, dy = (image.width - window.width) // 2, (image.height - window.height) // 2
        if os.environ.get("JAM_TAB_STRIP_ONLY") == "1":
            check_tab_strip(desktop, showing, (dx, dy), output, cli)
            return
        rows = [rect(showing(Atspi.Role.LIST_ITEM, name)[0]) for name in ("project", "Maple", "Birch")]
        midpoints = [dy + r.y + r.height // 2 for r in rows]
        start = midpoints[0] + rows[0].height // 3
        last = midpoints[-1] - rows[-1].height // 4
        # A one-pixel trunk differs from the background to its left, including
        # across the parent/child seam and the margin between the two siblings.
        def ink(x, y):
            color = image.getpixel((x, y))
            return max(abs(a - b) for a, b in zip(color, image.getpixel((x - 3, y)))) >= 12

        x_range = range(dx + rows[0].x + 8, dx + rows[0].x + 55)
        trunk = next((x for x in x_range if all(ink(x, y) for y in range(start, last))), None)
        assert trunk is not None, f"Disjoint guides in x={x_range}, y={midpoints} (window origin {dx}, {dy})"
        for row, middle in zip(rows[1:], midpoints[1:]):
            # AT-SPI reports window-relative positions. Allow for GTK's native
            # surface inset when locating the single-pixel horizontal stroke.
            def elbow_at(y):
                x = trunk + 4
                pixel = image.getpixel((x, y))
                return all(max(abs(a - b) for a, b in zip(pixel, image.getpixel((x, adjacent)))) >= 12
                           for adjacent in (y - 2, y + 2))

            elbow = next((y for y in range(middle - row.height // 4, middle + row.height // 4)
                          if elbow_at(y)), None)
            assert elbow is not None, "Missing worktree elbow"
            assert all(ink(trunk, y) for y in range(start, elbow + 1))
        assert not ink(trunk, elbow + 5), "Worktree guide extends past the last sibling"

        # Hold only this private daemon's reply so the pending frame is observable.
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as peer:
            peer.connect(os.environ["JAM_SOCKET"])
            credentials = peer.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, struct.calcsize("3i"))
            pid, uid, _ = struct.unpack("3i", credentials)
        assert uid == os.getuid() and Path(f"/proc/{pid}/exe").resolve().name == "jamd"

        @contextmanager
        def held_reply():
            os.kill(pid, signal.SIGSTOP)
            try:
                yield
            finally:
                os.kill(pid, signal.SIGCONT)

        # The toolbar and keyboard must agree on when this particular leaf
        # has room for a split, including after several nested splits.
        for key, label in ((18, "Split right"), (24, "Split down")):
            count = 1
            while count <= 6:
                focused = wait(lambda: next((t for t in showing(Atspi.Role.TEXT, "Terminal")
                                             if t.get_state_set().contains(Atspi.StateType.FOCUSED)), None),
                               "focused terminal before splitting")
                leaf = rect(focused)
                control = min(showing(Atspi.Role.PUSH_BUTTON, label),
                              key=lambda b: abs(rect(b).x + rect(b).width - leaf.x - leaf.width)
                              + abs(rect(b).y + rect(b).height - leaf.y))
                enabled = control.get_state_set().contains(Atspi.StateType.SENSITIVE)
                desktop.chord(29, 42, key)
                if not enabled:
                    time.sleep(.35)
                    assert len(showing(Atspi.Role.TEXT, "Terminal")) == count, (label, count, leaf)
                    break
                count += 1
                wait(lambda: len(showing(Atspi.Role.TEXT, "Terminal")) == count, f"{label} accepted")
                time.sleep(.25)
            assert 1 < count <= 6, (label, count)
            for remaining in reversed(range(1, count)):
                desktop.chord(29, 42, 17)
                wait(lambda: len(showing(Atspi.Role.TEXT, "Terminal")) == remaining, "nested split closed")
                time.sleep(.25)
        check_context_hover(desktop, showing, (dx, dy))
        check_tabs(desktop, showing, (dx, dy), output, reduced_motion, held_reply, cli)
        check_divider(desktop, showing, (dx, dy))
        check_pane_hover(desktop, showing, (dx, dy), output)
        pane = cli("workspace", "list")["State"]["workspaces"][0]["tabs"][0]["root"]["Leaf"]
        cli("status", "progress", "--pane", pane, "--step", "Fetch=100", "--step", "Build=50")
        check_progress_hover(desktop, showing, (dx, dy), output, reduced_motion)
        cli("status", "progress", "--pane", pane, "--clear")
        wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Task progress"), "progress cleared")
        def link_chip(title):
            return wait(lambda: showing(Atspi.Role.PUSH_BUTTON, title), title)[0]
        settings_button = rect(link_chip("Settings"))
        tab_button = rect(link_chip("Tab 1"))
        plus = rect(link_chip("New Tab"))
        assert tab_button.x < plus.x < settings_button.x
        assert max(tab_button.y, plus.y, settings_button.y) < min(
            tab_button.y + tab_button.height, plus.y + plus.height, settings_button.y + settings_button.height
        ), "Tabs, adjacent plus and settings must share the title bar"
        def set_tint(widget, color):
            r = rect(widget)
            desktop.move_to(dx + r.x + r.width // 2, dy + r.y + r.height // 2)
            desktop.click(0x111)
            tint = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Tint"), "tint submenu")[0]
            assert Atspi.Action.do_action(tint, 0)
            choice = wait(lambda: showing(Atspi.Role.RADIO_MENU_ITEM, color) or
                          showing(Atspi.Role.MENU_ITEM, color), color)[0]
            assert Atspi.Action.do_action(choice, 0)

        def tint_value(tab):
            entry = next(w for w in cli("workspace", "list")["State"]["workspaces"] if w["id"] == workspace)
            return (entry["tabs"][0] if tab else entry).get("tint")

        def child_has_parent_tint(teal):
            children = [rect(showing(Atspi.Role.LIST_ITEM, name)[0]) for name in ("Coordinator", "Maple", "Birch")]
            sample = desktop.frame()
            if sample is None:
                return False
            image = sample[1]
            last_child = children[-1]
            sidebar = image.getpixel((trunk - 5, dy + last_child.y + last_child.height + 16))
            for index, child in enumerate(children):
                seam = dy + child.y
                area = image.crop((dx + child.x + 50, seam, dx + child.x + 95, seam + child.height))
                icon = any(max(abs(c - ref) for c, ref in zip(pixel, (113, 185, 180))) <= 8
                           for pixel in area.getdata())
                # The selected root has its own highlight. Check the first child
                # just below that edge, then sample both sides of the sibling seams.
                start = seam + child.height // 2 if index == 0 else seam - 5
                band = [image.getpixel((trunk - 5, y)) for y in range(start, max(start + 1, seam + 12))]
                if icon != teal or any((pixel != sidebar) != teal for pixel in band):
                    return False
            return True

        for tab in (True, False):
            if not tab:
                agent = cli("coordinate", "start", "--workspace", workspace, "--provider", "codex")["Coordination"]["agent"]
                wait(lambda: showing(Atspi.Role.LIST_ITEM, "Coordinator"), "coordinator row")
            for color, expected in (("Teal", "#71B9B4"), ("Default", None if tab else "default")):
                widget = link_chip("Tab 1") if tab else showing(Atspi.Role.LIST_ITEM, "project")[0]
                set_tint(widget, color)
                wait(lambda: tint_value(tab) == expected, f"saved {color} tint")
                if not tab:
                    wait(lambda: child_has_parent_tint(color == "Teal"),
                         f"{color} tint on the coordinator, worktrees, and continuous group background")
        cli("pane", "close", "--pane", agent["pane"])
        wait(lambda: not showing(Atspi.Role.LIST_ITEM, "Coordinator"), "closed coordinator")
        assert Atspi.Action.do_action(link_chip("Collapse project"), 0)
        wait(lambda: not showing(Atspi.Role.LIST_ITEM, "Maple"), "collapsed worktrees")
        assert Atspi.Action.do_action(link_chip("Expand project"), 0)
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "Maple"), "expanded worktrees")

        def context_action(title, action):
            r = rect(link_chip(title))
            px, py = dx + r.x + r.width - 3, dy + r.y + r.height // 2
            desktop.move_to(px, py)
            before = wait(desktop.frame, "preview chip")[1]
            desktop.click(0x111)
            item = wait(lambda: showing(Atspi.Role.MENU_ITEM, action), action)[0]
            if action == "Rename…":
                time.sleep(.2)
                menu = wait(desktop.frame, "preview context menu")[1]
                band = (px - 180, py + 62, px + 180, py + 63)
                change = ImageChops.difference(before.crop(band), menu.crop(band)).convert("L").point(
                    lambda v: 255 if v > 4 else 0).getbbox()
                assert change, ("invisible menu", band)
                left, right = change[0] - 180, change[2] - 180
                right_space = dx + window.width - px
                if right - left > right_space + 5:
                    assert abs(right) <= 10, ("menu should flip left", left, right, right_space)
                else:
                    assert abs(left) <= 10, ("menu should extend right", left, right, right_space)
            assert Atspi.Action.do_action(item, 0)
        cli("pane", "link", "add", "--pane", pane, "--name", "API docs", "--url", "http://localhost:9000")
        link_chip("API docs")
        context_action("API docs", "Rename…")
        entry = wait(lambda: showing(Atspi.Role.TEXT, "Name"), "preview name editor")[0]
        Atspi.EditableText.set_text_contents(entry, "Documentation")
        assert Atspi.Action.do_action(link_chip("Rename"), 0)
        link_chip("Documentation")
        context_action("Documentation", "Copy URL")
        context_action("Documentation", "Remove Chip")
        wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Documentation"), "chip retired")
        assert cli("pane", "link", "list", "--pane", pane)["PaneLinks"] == []
        for i in range(8):
            cli("pane", "link", "add", "--pane", pane, "--name", f"Documentation preview {i}",
                "--url", f"http://localhost:{9001+i}")
        overflow = link_chip("More preview links")
        r = rect(overflow)
        desktop.move_to(dx + r.x + r.width // 2, dy + r.y + r.height // 2)
        desktop.click()
        link_chip("Documentation preview 7")
        desktop.chord(1)
        for link in cli("pane", "link", "list", "--pane", pane)["PaneLinks"]:
            cli("pane", "link", "remove", link["id"], "--pane", pane)
        wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "More preview links"), "overflow retired")
        check_rename(desktop, showing, (dx, dy), cli)

        def terminals(count):
            def matching():
                nodes = showing(Atspi.Role.TEXT, "Terminal")
                return nodes if len(nodes) == count else None
            return wait(matching, f"{count} visible terminals")

        # Closing from a nested vertical split should grow its sibling vertically
        # without changing the width of the independent left pane.
        desktop.chord(29, 42, 18)
        terminals(2)
        time.sleep(.28)
        state = cli("workspace", "list")["State"]
        tab = next(w for w in state["workspaces"] if w["id"] == workspace)["tabs"][0]
        right = tab["root"]["Split"]["b"]["Leaf"]
        cli("pane", "split", "--pane", right, "--direction", "down")
        terminals(3)
        time.sleep(.28)

        def measure_close(axis, close_top_or_left, label):
            nodes = showing(Atspi.Role.TEXT, "Terminal")
            if axis == "height":
                nodes = sorted(nodes, key=lambda w: rect(w).x)[-2:]
            nodes.sort(key=lambda w: rect(w).y if axis == "height" else rect(w).x)
            survivor = nodes[1 if close_top_or_left else 0]
            before = getattr(rect(survivor), axis)
            closing = rect(nodes[0 if close_top_or_left else 1])
            if axis == "height":
                # Click the close button on the top pane of the inner split.
                buttons = showing(Atspi.Role.PUSH_BUTTON, "Close terminal")
                button = min(buttons, key=lambda w: abs(rect(w).y + rect(w).height - closing.y)
                             + abs(rect(w).x + rect(w).width - closing.x - closing.width))
                bounds = rect(button)
                desktop.move_to(dx + bounds.x + bounds.width / 2, dy + bounds.y + bounds.height / 2)
                time.sleep(.06)
                desktop.click()
            else:
                desktop.move_to(dx + closing.x + closing.width / 2, dy + closing.y + closing.height / 2)
                desktop.click()
                desktop.chord(29, 42, 17)  # Ctrl+Shift+W
            samples = []
            until = time.monotonic() + .65
            while time.monotonic() < until:
                try:
                    size = getattr(rect(survivor), axis)
                except GLib.Error:
                    # GTK re-registers accessibility nodes when the split tree
                    # is promoted. Resolve the final pane in the current tree.
                    break
                if size > 0:
                    samples.append(size)
                time.sleep(.004)
            remaining = terminals(2 if axis == "height" else 1)
            final = max(remaining, key=lambda w: rect(w).x)
            after = getattr(rect(final), axis)
            interior = sorted({size for size in samples if before + 2 < size < after - 2})
            assert after > before * 1.7, (label, before, after)
            if reduced_motion:
                assert not interior, (label, interior)
            else:
                assert len(interior) >= 2, (label, before, samples, after)
            return {"initial": before, "intermediate": interior, "final": after}

        measures = {"nested_vertical": measure_close("height", True, "close top pane")}
        terminals(2)
        measures["horizontal"] = measure_close("width", False, "close right pane")
        terminals(1)
        root = next(w for w in cli("workspace", "list")["State"]["workspaces"] if w["id"] == workspace)
        assert root["tabs"][0]["root"] == tab["root"]["Split"]["a"], root
        wait(lambda: any(n.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for n in showing(Atspi.Role.TEXT, "Terminal")), "surviving terminal focus")
        # Keep keyboard delivery on the same hardware-keycode path as the close shortcut.
        codes = {"t": 20, "o": 24, "u": 22, "c": 46, "h": 35, " ": 57, "s": 31,
                 "r": 19, "v": 47, "i": 23, "e": 18, "d": 32, "\n": 28}
        for char in "touch survived\n":
            desktop.chord(codes[char])
        try:
            wait((project / "survived").is_file, "keyboard input in the surviving terminal")
        except RuntimeError:
            wait(desktop.frame, "final screen")[1].save(output / "focus-failure.png")
            print(cli("pane", "capture", "--pane", root["tabs"][0]["root"]["Leaf"]), flush=True)
            print([(w.get_role_name(), w.get_name()) for w in widgets(app.pid)
                   if w.get_state_set().contains(Atspi.StateType.FOCUSED)], flush=True)
            raise
        (output / "close-motion.json").write_text(json.dumps(measures, indent=2) + "\n")

        def measure_sidebar(anchor, trigger, direction, label):
            # Measure a surviving neighbour. The departing item becomes
            # inaccessible as soon as it stops accepting input.
            start = rect(anchor).y
            positions = [start]
            until = time.monotonic() + 10
            changed = time.monotonic()
            with ThreadPoolExecutor(max_workers=1) as worker:
                action = worker.submit(trigger)
                while time.monotonic() < until:
                    position = rect(anchor).y
                    if position != positions[-1]:
                        positions.append(position)
                        changed = time.monotonic()
                    if action.done():
                        action.result()
                        if start != position and time.monotonic() - changed > .30:
                            break
                    time.sleep(.004)
            end = positions[-1]
            assert (end - start) * direction >= 10, (label, positions)
            interior = {pos for pos in positions if min(start, end) + 2 < pos < max(start, end) - 2}
            if reduced_motion:
                assert not interior, (label, positions)
            else:
                assert len(interior) >= 2, (label, positions)
            return positions

        local = showing(Atspi.Role.GROUPING, "Local")[0]
        changes = {"add_machine": measure_sidebar(local, lambda: cli(
            "remote", "add", "Offline fixture", "jam-fixture@127.0.0.1"), -1, "adding machine")}
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "Offline fixture"), "remote workspace group")
        remote = showing(Atspi.Role.LIST_ITEM, "Offline fixture")[0]
        wait(lambda: showing(Atspi.Role.LABEL, "Server unavailable"), "offline machine status")
        check_machines(desktop, showing, (dx, dy), output)
        check_settings(desktop, showing, (dx, dy), output)
        check_reorder(desktop, lambda: showing(Atspi.Role.LIST_ITEM), (dx, dy),
                      cli, output, reduced_motion)
        changes["add_worktree"] = measure_sidebar(remote, lambda: cli(
            "worktree", "create", "--workspace", workspace, "--branch", "Elm",
            "--path", str(Path.home() / "Elm")), 1, "adding worktree")
        elm = next(w["id"] for w in cli("workspace", "list")["State"]["workspaces"] if w["name"] == "Elm")
        changes["close_worktree"] = measure_sidebar(remote, lambda: cli(
            "workspace", "close", "--workspace", elm), -1, "closing worktree")
        changes["add_workspace"] = measure_sidebar(remote, lambda: desktop.chord(
            29, 42, 49), 1, "adding local workspace")  # Ctrl+Shift+N
        wait(lambda: showing(Atspi.Role.TEXT, "Terminal"), "new local terminal")

        def close_home_workspace():
            home_id = next(w["id"] for w in cli("workspace", "list")["State"]["workspaces"]
                           if w["path"] == str(Path.home()))
            cli("workspace", "close", "--workspace", home_id)

        changes["close_workspace"] = measure_sidebar(remote, close_home_workspace, -1, "closing workspace")
        before = row_names()
        remote_index = before.index("Offline fixture")
        expected = before[:remote_index] + ["~"] + before[remote_index:]
        def select_row(name):
            row = showing(Atspi.Role.LIST_ITEM, name)[0]
            box = rect(row)
            desktop.move_to(dx + box.x + box.width / 2, dy + box.y + box.height / 2)
            desktop.click()
            wait(lambda: row.get_state_set().contains(Atspi.StateType.SELECTED), f"selected {name}")

        with held_reply():
            desktop.chord(29, 42, 49)  # Ctrl+Shift+N
            wait(lambda: showing(Atspi.Role.LIST_ITEM, "~"), "pending local workspace")
            assert row_names() == expected, ("pending", row_names())
        wait(lambda: showing(Atspi.Role.TEXT, "Terminal"), "created terminal")
        assert row_names() == expected, ("created", row_names())
        select_row("Maple")
        desktop.chord(29, 42, 50)  # Ctrl+Shift+M from a child checkout
        wait(lambda: showing(Atspi.Role.TEXT, "Branch name"), "worktree branch field")
        for ch in "cedar":
            desktop.key(ord(ch))
        insert_at = expected.index("~")
        expected.insert(insert_at, "cedar")
        with held_reply():
            desktop.key(0xff0d)
            pending = wait(lambda: showing(Atspi.Role.LIST_ITEM, "cedar"), "pending child worktree")[0]
            spinner = wait(lambda: showing(Atspi.Role.IMAGE, "Creating workspace"),
                           "pending worktree icon")[0]
            assert rect(spinner).y in range(rect(pending).y, rect(pending).y + rect(pending).height)
            assert row_names() == expected, ("pending worktree", row_names())
        wait(lambda: showing(Atspi.Role.TEXT, "Terminal"), "created worktree terminal")
        assert not showing(Atspi.Role.IMAGE, "Creating workspace")
        assert showing(Atspi.Role.LIST_ITEM, "cedar") == [pending]
        assert row_names() == expected, ("created worktree", row_names())
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "cedar")[0].get_extents(
            Atspi.CoordType.WINDOW).height == rect(showing(Atspi.Role.LIST_ITEM, "Maple")[0]).height,
            "settled worktree")
        check_workspace_group_drag(desktop, lambda: showing(Atspi.Role.LIST_ITEM), (dx, dy), cli)
        remote_id = next(r["id"] for r in cli("remote", "list") if r["name"] == "Offline fixture")
        changes["remove_machine"] = measure_sidebar(local, lambda: cli(
            "remote", "remove", remote_id), 1, "removing offline machine")
        (output / "sidebar-motion.json").write_text(json.dumps(changes, indent=2) + "\n")
        wait(lambda: not showing(Atspi.Role.LIST_ITEM, "Offline fixture"), "removed remote section")

        select_row("Maple")
        terminals(1)
        desktop.type_command("exit")
        wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Start Shell"), "stopped worktree")
        select_row("project")
        terminals(1)
        select_row("Maple")
        wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Start Shell"), "reselected stopped worktree")
        # Make a subsequent round trip through the client before examining its log.
        select_row("project")
        terminals(1)
        desktop.type_command("touch reselected")
        wait((project / "reselected").is_file, "input after selecting a stopped pane")
        assert "Jam: pane is stopped or missing" not in (output / "client.log").read_text()
        # Regroup a running checkout from another repository. The public state
        # and a shell alias distinguish a move from creation of a replacement PTY.
        other = Path.home() / "orchard"
        subprocess.run(["git", "init", "-q", "-b", "main", other], check=True)
        subprocess.run(["git", "-C", other, "-c", "user.name=Fixture", "-c",
                        "user.email=fixture@example.invalid", "commit", "-q", "--allow-empty",
                        "-m", "Fixture"], check=True)
        def workspaces():
            return cli("workspace", "list")["State"]["workspaces"]

        cli("workspace", "create", str(other), "--name", "Orchard")
        owner = next(w for w in workspaces() if w["name"] == "Orchard")
        checkout = Path.home() / "Fern"
        cli("worktree", "create", "--workspace", owner["id"], "--branch", "Fern",
            "--path", str(checkout))
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "Fern"), "foreign checkout")
        select_row("Fern")
        terminals(1)
        desktop.type_command("alias proof=touch")
        desktop.type_command("proof before-move")
        wait((checkout / "before-move").is_file, "live shell in foreign checkout")
        before = next(w for w in workspaces() if w["name"] == "Fern")
        r = rect(showing(Atspi.Role.LIST_ITEM, "Fern")[0])
        desktop.move_to(dx + r.x + r.width // 2, dy + r.y + r.height // 2)
        desktop.click(0x111)
        move = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Move to Workspace…"), "move action")[0]
        assert Atspi.Action.do_action(move, 0)
        destination = wait(lambda: showing(Atspi.Role.LABEL, str(project)), "project destination")[0]
        r = rect(destination)
        desktop.move_to(dx + r.x + r.width // 2, dy + r.y + r.height // 2)
        desktop.click()
        assert Atspi.Action.do_action(link_chip("Move"), 0)
        def moved():
            return next((w for w in workspaces() if w["id"] == before["id"] and
                         w["parent"] == workspace), None)
        after = wait(moved, "regrouped workspace")
        assert after["path"] == before["path"] and after["tabs"] == before["tabs"]
        assert Atspi.Action.do_action(link_chip("Collapse orchard"), 0)
        wait(lambda: not showing(Atspi.Role.LIST_ITEM, "Fern"), "hidden repository group")
        assert showing(Atspi.Role.LIST_ITEM, "Maple")
        assert Atspi.Action.do_action(link_chip("Expand orchard"), 0)
        wait(lambda: showing(Atspi.Role.LIST_ITEM, "Fern"), "expanded repository group")
        select_row("Fern")
        terminals(1)
        desktop.type_command("proof after-move")
        wait((checkout / "after-move").is_file, "same shell following regroup")
        # Fill the title bar and select a tab past the initial viewport.
        # The plus button stays beside the strip and the selected chip scrolls into view.
        strip_start = rect(link_chip("Tab 1")).x
        for n in range(2, 16):
            assert Atspi.Action.do_action(link_chip("New Tab"), 0)
            wait(lambda: any(w["id"] == after["id"] and len(w["tabs"]) == n
                             for w in workspaces()), f"created tab {n}")
        geometry = {}
        def last_tab_visible():
            last = rect(link_chip("Tab 15"))
            add = rect(link_chip("New Tab"))
            first = showing(Atspi.Role.PUSH_BUTTON, "Tab 1")
            frame = rect(showing(Atspi.Role.FRAME)[0])
            geometry.update(first=rect(first[0]).x if first else None, initial=strip_start,
                            last=last.x, width=last.width, plus=add.x, window=frame.width)
            return geometry if (last.width > 0 and strip_start <= last.x and last.x + last.width <= add.x
                                and add.x + add.width < frame.width - 80
                                and (not first or rect(first[0]).x < strip_start - 20)) else None
        try:
            wait(last_tab_visible, "active tab in the scrolled title bar")
        finally:
            (output / "tab-overflow.json").write_text(json.dumps(geometry, indent=2) + "\n")
        print("Workspace guides, pane resizing, sidebar motion, pending placement and stopped-pane selection verified.", flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
