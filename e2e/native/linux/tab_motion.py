"""Measure the tab strip and pane surface on the private Wayland display."""
import json
import time

from measure_terminal import Atspi, GLib, INPUT, wait, widgets
from PIL import ImageChops


def check_workspace_fade(desktop, showing, origin, strip_area, name, output, reduced=False):
    select_row = showing(Atspi.Role.LIST_ITEM, name)[0]
    r = select_row.get_extents(Atspi.CoordType.WINDOW)
    dx, dy = origin
    desktop.move_to(dx + r.x + r.width // 2, dy + r.y + r.height // 2)
    before = wait(desktop.frame, "settled tab strip")[1].crop(strip_area).convert("L")
    desktop.click()
    frames = []
    end = time.monotonic() + .35
    while time.monotonic() < end:
        sample = desktop.frame(timeout_ms=20)
        if sample:
            frames.append(sample[1].crop(strip_area).convert("L"))
    assert frames, "No workspace switch frames"
    after = wait(desktop.frame, "destination tab strip")[1].crop(strip_area).convert("L")
    # A crossfade may change only pixels that differ between the two
    # settled strips. Squeezed labels and moving borders leave that area.
    unchanged = ImageChops.difference(before, after).point(lambda n: 255 if n <= 2 else 0)
    if not reduced:
        def distance(first, second):
            return sum(level * count for level, count in
                       enumerate(ImageChops.difference(first, second).histogram()))
        total = distance(before, after)
        assert total > 0 and any(.05 * total < distance(before, frame) < .95 * total
                                 for frame in frames), ("missing intermediate fade frame", name)
    for frame in frames:
        unexpected = ImageChops.multiply(ImageChops.difference(before, frame), unchanged)
        stray = unexpected.point(lambda n: 255 if n > 12 else 0).histogram()[255]
        if stray >= 12:
            for label, image in (("before", before), ("during", frame), ("after", after)):
                image.save(output / f"workspace-switch-{name}-{label}.png")
            raise AssertionError(("tab content moved during workspace fade", name, stray))


def check_tabs(desktop, showing, origin, output, reduced, held_reply, cli):
    dx, dy = origin

    def button(name):
        return wait(lambda: showing(Atspi.Role.PUSH_BUTTON, name), name)[0]

    def bounds(widget):
        return widget.get_extents(Atspi.CoordType.WINDOW)

    def point(widget):
        b = bounds(widget)
        return dx + b.x + b.width // 2, dy + b.y + b.height // 2

    def samples(action, observe, duration=.55):
        desktop.frame()
        action()
        result = []
        end = time.monotonic() + duration
        while time.monotonic() < end:
            sample = desktop.frame(timeout_ms=35)
            if sample:
                result.append(observe(sample[1]))
        assert result, "The compositor presented no frames"
        return result

    def activate(name):
        assert Atspi.Action.do_action(button(name), 0)

    one = button("Tab 1")
    assert not showing(Atspi.Role.PUSH_BUTTON, "Command Palette")
    pane = bounds(showing(Atspi.Role.TEXT, "Terminal")[0])
    x, y = dx + pane.x + pane.width * 3 // 4, dy + pane.y + pane.height * 3 // 4
    cx, cy = dx + pane.x + pane.width // 2, dy + pane.y + pane.height // 2
    feedback_area = (cx - 80, cy - 35, cx + 80, cy + 40)
    def contrast(frame):
        low, high = frame.crop(feedback_area).convert("L").getextrema()
        return high - low

    # The private daemon can hold the reply independently of GTK's frame
    # clock. Observe the actual spinner and text in the middle of the pane.
    desktop.move_to(2, 2)
    with held_reply():
        started = time.monotonic()
        desktop.chord(29, 42, 20)  # Ctrl+Shift+T
        observed = []
        while time.monotonic() - started < .75:
            sample = desktop.frame(timeout_ms=20)
            if sample:
                observed.append((round(time.monotonic() - started, 3), contrast(sample[1])))
        assert any(t < .18 for t, _ in observed), observed
        assert all(level < 5 for t, level in observed if t < .18), observed
        peak = max(level for _, level in observed)
        assert peak > 40 and showing(Atspi.Role.LABEL, "Starting terminal"), observed
        if not reduced:
            assert any(t >= .18 and 5 < level < peak * .88 for t, level in observed), observed
        (output / "terminal-start-feedback.json").write_text(json.dumps(observed) + "\n")
    wait(lambda: showing(Atspi.Role.TEXT, "Terminal") and not showing(Atspi.Role.LABEL, "Starting terminal"),
         "new terminal replaces slow-start feedback")
    desktop.move_to(*point(button("Tab 2")))
    desktop.click(0x112)
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Tab 2"), "first tab restored")
    time.sleep(.35)
    # In a blank part of the terminal the placeholder, GTK clear and first PTY
    # texture must all use the same surface as the already-visible terminal.
    surface = wait(desktop.frame, "initial terminal surface")[1].getpixel((x, y))
    for action, cleanup in [
        (lambda: activate("New Tab"), None),
        (lambda: desktop.chord(29, 42, 18), lambda: desktop.chord(29, 42, 17)),
        (lambda: desktop.chord(29, 42, 24), lambda: desktop.chord(29, 42, 17)),
    ]:
        snapshots = samples(action, lambda frame: (frame.getpixel((x, y)), contrast(frame)))
        colors = [color for color, _ in snapshots]
        # A moving divider may briefly cross the sample. Pure black is never
        # a Midnight terminal or divider in either color scheme.
        assert (0, 0, 0) not in colors and surface in colors, (surface, colors)
        if cleanup is None:
            assert all(level < 5 for _, level in snapshots), ("fast tab flashed startup feedback", snapshots)
        else:
            cleanup()
        wait(lambda: len(showing(Atspi.Role.TEXT, "Terminal")) == 1, "single terminal")
        time.sleep(.24)
    activate("New Tab")
    three = button("Tab 3")
    two = button("Tab 2")
    plus = button("New Tab")
    time.sleep(.25)

    def geometry():
        return [(b.x, b.width, b.height) for b in map(bounds, (one, two, three, plus))]

    stable = geometry()
    for chip in (two, one, three):
        desktop.move_to(*point(chip))
        desktop.click()
        wait(lambda: any(t.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for t in showing(Atspi.Role.TEXT, "Terminal")), "tab selection completed")
        assert geometry() == stable, (stable, geometry())

    # Keep the button held while crossing the second tab's original center.
    # An off-center grab distinguishes a chip-center threshold from a pointer threshold.
    sx, sy = point(one)
    sx += bounds(one).width // 4
    boundary = point(two)[0] - point(one)[0]
    def held(pressed):
        desktop.call(INPUT, desktop.remote, ".Session", "NotifyPointerButton",
                     GLib.Variant("(ib)", (0x110, pressed)))
    desktop.move_to(sx, sy)
    held(True)
    try:
        for offset in (10, 22, boundary + 1):
            desktop.move_to(sx + offset, sy)
            time.sleep(.10)
        assert bounds(two).x == stable[1][0], ("early tab swap", stable, geometry())
        desktop.move_to(sx + boundary + 8, sy)
        try:
            wait(lambda: abs(bounds(two).x - stable[0][0]) <= 1, "sibling moves while tab is held", 2)
        except RuntimeError:
            wait(desktop.frame, "held drag diagnostic")[1].save(output / "tab-drag-observed.png")
            print("held geometry", stable, geometry(), sx, sy, boundary, flush=True)
            raise
        desktop.move_to(sx + boundary - 1, sy)
        time.sleep(.24)
        assert abs(bounds(two).x - stable[0][0]) <= 1, "tab jumped inside the swap dead band"
        desktop.move_to(sx + boundary - 8, sy)
        wait(lambda: bounds(two).x == stable[1][0], "reversing a held tab")
        desktop.chord(1)
    finally:
        held(False)
    desktop.move_to(x, y)
    time.sleep(.28)  # Allow the compositor to relinquish the drag's pointer grab.
    assert geometry() == stable, (stable, geometry())

    mx, my = point(two)
    desktop.move_to(mx, my)
    closed = wait(desktop.frame, "closed menu")[1]
    desktop.click(0x111)
    try:
        wait(lambda: showing(Atspi.Role.MENU_ITEM, "Close Tab"), "open tab context menu")
    except RuntimeError:
        wait(desktop.frame, "menu diagnostic")[1].save(output / "tab-menu-observed.png")
        raise
    time.sleep(.18)
    opened = wait(desktop.frame, "open menu")[1]
    # The first full menu row should begin at the pointer's x coordinate.
    band = (mx - 100, my + 71, mx + 190, my + 72)
    changed = ImageChops.difference(closed.crop(band), opened.crop(band)).convert("L").point(
        lambda value: 255 if value > 5 else 0).getbbox()
    if not changed or not -10 <= changed[0] - 100 <= 10:
        closed.save(output / "tab-menu-before.png")
        opened.save(output / "tab-menu-after.png")
        raise AssertionError(("menu anchor", changed, band))
    assert not any(item.get_state_set().contains(Atspi.StateType.FOCUSED)
                   for item in showing(Atspi.Role.MENU_ITEM)), "Opening the menu preselected an action"
    desktop.chord(108)  # Down selects the first action when using the keyboard.
    try:
        wait(lambda: any(item.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for item in showing(Atspi.Role.MENU_ITEM, "Rename")), "keyboard selection in context menu")
    except RuntimeError:
        print([(w.get_role_name(), w.get_name()) for w in widgets(one.get_process_id())
               if w.get_state_set().contains(Atspi.StateType.FOCUSED)], flush=True)
        raise
    desktop.chord(108)  # Down to Tint, Right into its choices.
    desktop.chord(106)
    wait(lambda: any(w.get_state_set().contains(Atspi.StateType.FOCUSED)
                     for role in (Atspi.Role.MENU_ITEM, Atspi.Role.RADIO_MENU_ITEM) for w in showing(role, "Default")),
         "keyboard-opened submenu focuses its first choice")
    desktop.chord(105)
    wait(lambda: any(w.get_state_set().contains(Atspi.StateType.FOCUSED)
                     for w in showing(Atspi.Role.MENU_ITEM, "Tint")), "Left returns to Tint")
    desktop.move_to(x, y)
    desktop.click()
    wait(lambda: not showing(Atspi.Role.MENU_ITEM, "Close Tab"), "outside click dismisses menu")

    r = bounds(two)
    area = (dx + r.x + 10, dy + r.y + r.height // 3,
            dx + r.x + r.width - 9, dy + r.y + 2 * r.height // 3)
    desktop.move_to(dx + r.x + r.width - 4, dy + r.y + r.height // 2)
    def phase(image):
        low, high = image.crop(area).convert("L").getextrema()
        return [bounds(three).x, high - low]
    before = phase(wait(desktop.frame, "old chip")[1])
    desktop.click(0x111)
    close = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Close Tab"), "close tab action")[0]
    for _ in range(3):
        desktop.chord(108)
        if close.get_state_set().contains(Atspi.StateType.FOCUSED):
            break
    wait(lambda: close.get_state_set().contains(Atspi.StateType.FOCUSED), "keyboard focus on Close Tab")
    motion = samples(lambda: desktop.chord(28), phase)
    end = bounds(three).x
    assert end < before[0] - 15, (before, motion, end)
    if not reduced:
        assert any(pos == before[0] and 2 < contrast < before[1] * .9
                   for pos, contrast in motion), ("chip must fade in its original slot", before, motion)
        assert any(end + 1 < pos < before[0] - 1 for pos, _ in motion), ("neighbour must slide", motion)
    (output / "tab-close-motion.json").write_text(json.dumps(motion) + "\n")

    # Workspaces with different tab counts crossfade in place.
    for name in ("Tab 2", "Tab 4", "Tab 5"):
        activate("New Tab")
        button(name)
    time.sleep(.26)
    first = bounds(one)
    first_x = first.x
    wide_end = bounds(plus).x + bounds(plus).width
    strip_area = (dx + first_x, dy + first.y, dx + wide_end, dy + first.y + first.height)

    check_workspace_fade(desktop, showing, origin, strip_area, "Maple", output, reduced)
    assert bounds(button("Tab 1")).x == first_x
    assert bounds(button("New Tab")).x < wide_end - 30
    desktop.chord(29, 42, 17)
    new_terminal = button("New Terminal")
    assert showing(Atspi.Role.LABEL, "No terminals")
    pid = new_terminal.get_process_id()
    time.sleep(.25)
    focused = [w.get_name() for w in widgets(pid)
               if w.get_state_set().contains(Atspi.StateType.FOCUSED)]
    assert not focused, ("Unexpected focus after keyboard close", focused)
    with held_reply():
        desktop.move_to(*point(new_terminal))
        desktop.click()
        wait(lambda: showing(Atspi.Role.LABEL, "Starting terminal"), "restoring a delayed pane")
        assert showing(Atspi.Role.PUSH_BUTTON, "Tab 1") and not showing(Atspi.Role.PUSH_BUTTON, "Tab 2")
    wait(lambda: showing(Atspi.Role.TEXT, "Terminal"), "restored empty tab")
    time.sleep(.26)
    check_workspace_fade(desktop, showing, origin, strip_area, "project", output, reduced)
    assert bounds(button("Tab 1")).x == first_x
    # Drop Tab 5 immediately after Tab 3, then close Tab 3. The next
    # selection must follow the displayed order, even after a reorder.
    five, two = button("Tab 5"), button("Tab 2")
    sx, sy = point(five)
    desktop.move_to(sx, sy)
    held(True)
    try:
        for xx in (sx - 12, point(button("Tab 4"))[0] - 14, point(two)[0] - 14):
            desktop.move_to(xx, sy)
            time.sleep(.12)
    finally:
        held(False)

    def workspace():
        return next(w for w in cli("workspace", "list")["State"]["workspaces"] if w["name"] == "project")

    wait(lambda: [t["name"] for t in workspace()["tabs"]] ==
         ["Tab 1", "Tab 3", "Tab 5", "Tab 2", "Tab 4"], "committed tab order")
    ids = {t["name"]: t["root"]["Leaf"] for t in workspace()["tabs"]}
    activate("Tab 3")
    wait(lambda: workspace()["active_pane"] == ids["Tab 3"], "middle tab has terminal focus")
    desktop.move_to(*point(button("Tab 3")))
    desktop.click(0x112)
    desktop.move_to(x, y)
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Tab 3"), "middle tab closed")
    wait(lambda: workspace()["active_pane"] == ids["Tab 5"], "reordered neighbour has terminal focus")
    time.sleep(.35)
    for name in ("Tab 5", "Tab 4", "Tab 2"):
        desktop.move_to(*point(button(name)))
        desktop.click(0x112)
        wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, name), "original tabs restored")

    activate("Tab 1")


def check_divider(desktop, showing, origin):
    dx, dy = origin
    terminal = showing(Atspi.Role.TEXT, "Terminal")[0]
    def left():
        return terminal.get_extents(Atspi.CoordType.WINDOW).x
    # The terminal is inset six pixels inside the detail column. Find the
    # column boundary from the sidebar view rather than a theme-dependent glyph.
    start = left()
    x, y = dx + start - 11, dy + 220
    def held(down):
        desktop.call(INPUT, desktop.remote, ".Session", "NotifyPointerButton", GLib.Variant("(ib)", (0x110, down)))
    desktop.move_to(x, y)
    held(True)
    try:
        for delta in (24, 58, 95, 50, 0):
            desktop.move_to(x + delta, y)
            wait(lambda: abs(left() - start - delta) <= 2, "sidebar follows the pointer")
            until = time.monotonic() + .10
            while time.monotonic() < until:
                assert abs(left() - start - delta) <= 2, ("sidebar moved while pointer was held still", delta, left())
    finally:
        held(False)


def check_tab_strip(desktop, showing, origin, output, cli):
    dx, dy = origin

    def button(name):
        return wait(lambda: showing(Atspi.Role.PUSH_BUTTON, name), name)[0]

    def rect(widget):
        return widget.get_extents(Atspi.CoordType.WINDOW)

    def geometry(name):
        r = rect(button(name))
        return r.x, r.y, r.width, r.height

    def mid(widget):
        r = rect(widget)
        return dx + r.x + r.width // 2, dy + r.y + r.height // 2

    def workspace():
        return next(w for w in cli("workspace", "list")["State"]["workspaces"] if w["name"] == "project")

    def create(index):
        assert Atspi.Action.do_action(button("New Tab"), 0)
        wait(lambda: len(workspace()["tabs"]) == index, f"tab {index} created")
        name = workspace()["tabs"][-1]["name"]
        button(name)
        return name

    def focus(name):
        pane = next(t["root"]["Leaf"] for t in workspace()["tabs"] if t["name"] == name)
        wait(lambda: workspace()["active_pane"] == pane, f"{name} receives the first click")
        wait(lambda: any(t.get_state_set().contains(Atspi.StateType.FOCUSED)
                         for t in showing(Atspi.Role.TEXT, "Terminal")), "terminal owns keyboard focus")

    def click(name):
        desktop.move_to(*mid(button(name)))
        desktop.click()
        focus(name)

    create(2)
    time.sleep(.28)
    names = ("Tab 1", "Tab 2", "New Tab")
    original = [geometry(n) for n in names]
    for name in names[:2]:
        click(name)
        assert [geometry(n) for n in names] == original
    create(3)
    create(4)
    titles = ["Windows plans", "Port Windows", "Implement CLI", "SSH transport"]
    before = workspace()
    for tab, name in zip(before["tabs"], titles):
        cli("tab", "rename", "--tab", tab["id"], "--name", name)
    time.sleep(.35)
    edges = [geometry(n) for n in titles]
    assert edges[0][0] == original[0][0], (edges, original)
    assert edges[-1][0] + edges[-1][2] <= geometry("New Tab")[0]
    for name in reversed(titles):
        click(name)
        assert [geometry(n) for n in titles] == edges

    sx, sy = mid(button(titles[-1]))
    sidebar = mid(showing(Atspi.Role.LIST_ITEM, "Maple")[0])
    def drag(cancel):
        desktop.move_to(sx, sy)
        desktop.pointer_button(0x110, True)
        try:
            desktop.move_to(sx - 14, sy + 3)
            time.sleep(.15)
            desktop.move_to(sidebar[0], sidebar[1])
            wait(lambda: geometry(titles[0])[0] > edges[0][0] + 30, "tab reorders above the sidebar")
            if cancel:
                wait(desktop.frame, "held chip")[1].save(output / "tab-drag-sidebar.png")
                desktop.chord(1)
        finally:
            desktop.pointer_button(0x110, False)
    drag(True)
    wait(lambda: [geometry(n) for n in titles] == edges, "Escape restores the order")
    assert [t["id"] for t in workspace()["tabs"]] == [t["id"] for t in before["tabs"]]
    drag(False)
    wait(lambda: [t["name"] for t in workspace()["tabs"]] == [titles[-1], *titles[:-1]],
         "drop over a workspace commits only the original row order")

    for index in range(5, 16):
        last_name = create(index)
    time.sleep(.3)
    start = original[0][0]
    add = geometry("New Tab")[0]
    last = geometry(last_name)
    assert start <= last[0] and last[0] + last[2] <= add
    settings = geometry("Settings")[0]
    assert 0 < settings - add < 100, ("unused toolbar width", settings, add)
    visible = [(t["name"], geometry(t["name"])) for t in workspace()["tabs"]
               if showing(Atspi.Role.PUSH_BUTTON, t["name"])]
    # Select the first visible chip, including one clipped at the left edge.
    name, (left, top, width, height) = next(
        entry for entry in visible if entry[1][0] + entry[1][2] > start + 3)
    desktop.move_to(dx + max(left, start) + 2, dy + top + height // 2)
    desktop.click()
    focus(name)
    wait(desktop.frame, "overflowing strip")[1].save(output / "tab-overflow.png")
    desktop.move_to(*mid(button(name)))
    desktop.pointer_button(0x110, True)
    try:
        desktop.move_to(dx + start, dy + top + 110)
        wait(lambda: geometry(titles[-1])[0] > start, "edge scroll reaches the first tab")
    finally:
        desktop.pointer_button(0x110, False)
    wait(lambda: workspace()["tabs"][0]["name"] == name, "edge scroll commits first position")
    print("Selected exact panes on the first click, kept stable widths, reordered and cancelled over the sidebar, and filled the overflow strip.", flush=True)
