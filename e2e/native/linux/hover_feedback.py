"""Check the visual result of a sustained pointer hover on a private display."""
import time

from PIL import ImageChops, ImageStat
from measure_terminal import Atspi, GLib, wait


def check_context_hover(desktop, showing, origin):
    dx, dy = origin
    bounds = showing(Atspi.Role.LIST_ITEM, "project")[0].get_extents(Atspi.CoordType.WINDOW)
    mx, my = dx + bounds.x + bounds.width // 2, dy + bounds.y + bounds.height // 2
    roles = (Atspi.Role.MENU_ITEM, Atspi.Role.RADIO_MENU_ITEM)
    focused = []

    def record(event, *_):
        if event.detail1 and event.source.get_role() in roles:
            focused.append(event.source.get_name())

    last_frame = None

    def observe(action, inspect_frame=None):
        nonlocal last_frame
        focused.clear()
        action()
        deadline = time.monotonic() + .32
        while time.monotonic() < deadline:
            sample = desktop.frame(timeout_ms=20)
            if sample:
                last_frame = sample[1]
                if inspect_frame:
                    inspect_frame(last_frame)
            while GLib.MainContext.default().pending():
                GLib.MainContext.default().iteration(False)
        # A stationary release can leave the entire composited image unchanged.
        assert last_frame is not None, "No compositor frame after pointer input"
        return last_frame

    def item(name):
        return wait(lambda: next((n for role in roles for n in showing(role, name)), None), name)

    terminal = showing(Atspi.Role.TEXT, "Terminal")[0]
    child = showing(Atspi.Role.LIST_ITEM, "Maple")[0].get_extents(Atspi.CoordType.WINDOW)
    cx = dx + child.x + child.width * 3 // 4
    cy = dy + child.y + child.height // 2
    sample = (int(cx) - 25, cy + 2)
    idle = observe(lambda: desktop.move_to(2, 2)).getpixel(sample)
    hovered = observe(lambda: desktop.move_to(cx, cy)).getpixel(sample)
    assert hovered != idle, "worktree should highlight under the pointer"
    def still_hovered(frame):
        assert frame.getpixel(sample) == hovered, "stationary RMB cleared the worktree highlight"

    try:
        observe(lambda: desktop.pointer_button(0x111, True), still_hovered)
        item("Rename")
    finally:
        desktop.pointer_button(0x111, False)
    still_hovered(observe(lambda: None, still_hovered))
    in_menu = observe(lambda: desktop.move_to(cx + 35, cy + 20)).getpixel(sample)
    assert in_menu == idle, "the worktree stayed highlighted after entering the context menu"
    assert Atspi.Action.do_action(item("New Worktree…"), 0)
    wait(lambda: showing(Atspi.Role.TEXT, "Branch name"), "new worktree dialog")
    cancel = showing(Atspi.Role.PUSH_BUTTON, "Cancel")[0]
    assert Atspi.Action.do_action(cancel, 0)
    wait(lambda: not showing(Atspi.Role.TEXT, "Branch name"), "dismissed worktree dialog")
    project = showing(Atspi.Role.LIST_ITEM, "project")[0]
    assert project.get_state_set().contains(Atspi.StateType.SELECTED), "worktree menu switched workspace"
    wait(lambda: terminal.get_state_set().contains(Atspi.StateType.FOCUSED), "original terminal focus")

    listener = Atspi.EventListener.new(record)
    listener.register("object:state-changed:focused")
    try:
        desktop.move_to(mx, my)
        menu_frame = observe(lambda: desktop.click(0x111))
        first = item("Rename").get_extents(Atspi.CoordType.WINDOW)
        assert not focused, ("menu item focused during opening", focused)

        tint = item("Tint").get_extents(Atspi.CoordType.WINDOW)
        tint_y = my + tint.y - first.y + tint.height // 2 + 6
        # Watch the space where the choices would appear, including frames
        # after the pointer has already crossed onto the next row.
        area = (mx + tint.width + 15, tint_y + 10, mx + tint.width + 95, tint_y + 50)
        background = menu_frame.crop(area).tobytes()

        def cross_tint():
            desktop.move_to(mx + 45, tint_y)
            time.sleep(.15)
            desktop.move_to(mx + 45, tint_y + tint.height)

        def choices_stay_closed(frame):
            assert frame.crop(area).tobytes() == background, "Tint opened during a quick pass"

        observe(cross_tint, choices_stay_closed)

        # Leave the pointer on the parent while each submenu opens, including
        # a submenu that was already visited and then closed.
        for parent, choice in (("Tint", "Default"), ("Add Coordinator", "Claude"), ("Tint", "Default")):
            row = item(parent).get_extents(Atspi.CoordType.WINDOW)
            y = my + row.y - first.y + row.height // 2 + 6

            def hover_until_open():
                desktop.move_to(mx + 45, y)
                item(choice)

            frame = observe(hover_until_open)
            if parent == "Tint":
                assert frame.crop(area).tobytes() != background, "Tint stayed closed during a hover"
            child = item(choice).get_extents(Atspi.CoordType.WINDOW)
            assert choice not in focused, ("submenu selected an unhovered item", choice, focused)
            # Compare the blank trailing ends of the first and second rows.
            x = mx + row.width + child.width
            cy = y + 7
            base = frame.getpixel((x, cy + child.height))
            assert frame.getpixel((x, cy)) == base, ("false hover fill", choice)
        highlight = observe(lambda: desktop.move_to(x - 25, cy))
        assert "Default" in focused and highlight.getpixel((x, cy)) != base, "actual hover missing"
    finally:
        listener.deregister("object:state-changed:focused")
    observe(lambda: desktop.move_to(mx + 45, y))
    item("Default")
    desktop.move_to(mx + 440, my + 220)
    wait(lambda: not any(showing(role, "Default") for role in roles), "fast exit closes Tint choices")
    assert showing(Atspi.Role.MENU_ITEM, "Tint"), "leaving the submenu dismissed the root menu"
    observe(lambda: desktop.move_to(mx + 45, y))
    item("Default")
    observe(lambda: desktop.move_to(x - 25, cy))
    item("Default")
    desktop.move_to(mx + 440, my + 220)
    wait(lambda: not any(showing(role, "Default") for role in roles), "exit from a submenu choice")
    assert showing(Atspi.Role.MENU_ITEM, "Tint")
    desktop.click()
    wait(lambda: not showing(Atspi.Role.MENU_ITEM, "Tint"), "outside click dismisses the root menu")
    desktop.move_to(mx, my)
    desktop.click(0x111)
    item("Tint")
    # Jump directly away from the opening corner, without entering any row.
    observe(lambda: desktop.move_to(mx - 60, my + 220))
    assert showing(Atspi.Role.MENU_ITEM, "Tint"), "pointer exit dismissed a top-level menu"
    desktop.chord(1)
    wait(lambda: not showing(Atspi.Role.MENU_ITEM, "Tint"), "Escape dismisses the root menu")


def check_pane_hover(desktop, showing, origin, output):
    dx, dy = origin
    close = showing(Atspi.Role.PUSH_BUTTON, "Close terminal")[0]
    box = close.get_extents(Atspi.CoordType.WINDOW)
    x = dx + box.x + box.width // 2
    y = dy + box.y + box.height // 2
    # Keep the cursor out of the region used for the tooltip comparison.
    area = (x - 125, y + 15, x + 6, y + 64)
    desktop.move_to(x - 135, y + 90)
    time.sleep(.25)
    before = wait(desktop.frame, "idle pane header")[1]
    # Hover inside the button, keeping the cursor clear of the upper half.
    desktop.move_to(x + 5, y + 5)
    time.sleep(1.4)
    after = wait(desktop.frame, "hovered pane header")[1]
    after.crop((x - 130, y - 25, x + 40, y + 90)).save(output / "pane-close-hover.png")
    below = ImageChops.difference(before.crop(area), after.crop(area))
    assert sum(n for n, rgb in below.getcolors(below.width * below.height) if max(rgb) > 18) < 50, "Close tooltip appeared"
    # Check the ink, not just the bounds of the button containing the X.
    icon = before.crop((x - 8, y - 8, x + 8, y + 8)).convert("L")
    background = icon.getpixel((0, 0))
    bounds = icon.point(lambda v: 255 if abs(v - background) > 40 else 0).getbbox()
    assert bounds and bounds[2] - bounds[0] >= 9 and bounds[3] - bounds[1] >= 9, ("Tiny or missing pane X", bounds)
    upper = (x - 9, y - 12, x + 9, y)
    assert ImageChops.difference(before.crop(upper), after.crop(upper)).getbbox() is None, "Close changed on hover"
    desktop.move_to(1, 1)


def check_progress_hover(desktop, showing, origin, output, reduced_motion):
    dx, dy = origin
    button = wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Task progress"), "summary progress bar")[0]
    r = button.get_extents(Atspi.CoordType.WINDOW)
    x, y = dx + r.x, dy + r.y
    desktop.move_to(1, 1)
    time.sleep(.25)
    idle = wait(desktop.frame, "idle summary bar")[1]
    desktop.move_to(x + r.width * 3 / 4, y + r.height / 2)
    time.sleep(.3)
    over = wait(desktop.frame, "hovered summary bar")[1]
    # Sample the button around the track, away from the pointer.
    area = (x + 5, y + 3, x + r.width // 2, y + r.height // 2 - 4)
    assert ImageChops.difference(idle.crop(area), over.crop(area)).getbbox() is None, "Bar acquired a hover fill"
    assert not showing(Atspi.Role.LABEL, "Fetch"), "Hover opened progress without activation"
    # Sample the popover below the anchor, clear of the pointer and terminal caret.
    region = (x - 85, y + r.height + 12, x + r.width, y + r.height + 86)
    background = idle.crop(region)
    opening = []
    desktop.click()
    deadline = time.monotonic() + .5
    while time.monotonic() < deadline:
        sample = desktop.frame(timeout_ms=20)
        if sample:
            opened = sample[1]
            delta = ImageChops.difference(background, opened.crop(region))
            opening.append(sum(ImageStat.Stat(delta).mean))
    assert opening and opening[-1] > 3, opening
    partial = [v for v in opening if .05 * opening[-1] < v < .95 * opening[-1]]
    if reduced_motion:
        assert not partial, opening
    else:
        assert len(set(partial)) >= 2, opening
    label = wait(lambda: showing(Atspi.Role.LABEL, "Fetch"), "progress details")[0]
    wait(lambda: showing(Atspi.Role.PROGRESS_BAR, "Build"), "second progress row")
    # GTK exposes the inner row, rows box, popover and anchor button as
    # successive ancestors. Measure to the outside of the popover.
    group = label.get_parent()
    ancestors = []
    while group and group.get_role() not in (Atspi.Role.PUSH_BUTTON, Atspi.Role.FRAME):
        bounds = group.get_extents(Atspi.CoordType.WINDOW)
        ancestors.append((group.get_role_name(), bounds.x, bounds.y, bounds.width, bounds.height))
        group = group.get_parent()
    first = label.get_extents(Atspi.CoordType.WINDOW)
    assert any(first.x - x >= 12 and first.y - y >= 12
               for _, x, y, _, _ in ancestors), (first.x, first.y, ancestors)
    opened.save(output / "pane-progress.png")
    desktop.chord(1)
    wait(lambda: not showing(Atspi.Role.LABEL, "Fetch"), "Escape dismisses progress")
    assert Atspi.Action.do_action(button, 0)
    wait(lambda: showing(Atspi.Role.LABEL, "Fetch"), "progress reopened")
    time.sleep(.25)
    assert showing(Atspi.Role.LABEL, "Fetch"), "Reopened progress disappeared"
    desktop.move_to(x - 160, y + 100)
    desktop.click()
    wait(lambda: not showing(Atspi.Role.LABEL, "Fetch"), "outside click dismisses progress")
    wait(lambda: any(n.get_state_set().contains(Atspi.StateType.FOCUSED)
                     for n in showing(Atspi.Role.TEXT, "Terminal")), "terminal focus after dismissal")


def check_machines(desktop, showing, origin, output):
    dx, dy = origin
    def box(node):
        return node.get_extents(Atspi.CoordType.WINDOW)
    def centre(node):
        r = box(node)
        return dx + r.x + r.width // 2, dy + r.y + r.height // 2
    heading = showing(Atspi.Role.LABEL, "MACHINES")[0]
    desktop.move_to(*centre(heading))
    desktop.click(0x111)
    desktop.move_to(*centre(showing(Atspi.Role.PUSH_BUTTON, "Add Machine")[0]))
    desktop.click()
    cancel = wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Cancel"), "one click opens Add Remote after a heading right-click")[0]
    assert Atspi.Action.do_action(cancel, 0)
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Cancel"), "dismiss Add Remote")
    for name, connected in (("Local", True), ("Offline fixture", False)):
        workspace_heading = showing(Atspi.Role.LIST_ITEM, name)[0]
        desktop.move_to(*centre(workspace_heading))
        desktop.click(0x111)
        create = wait(lambda: showing(Atspi.Role.MENU_ITEM, "New Workspace"),
                      f"{name} workspace heading menu")[0]
        assert [node.get_name() for node in showing(Atspi.Role.MENU_ITEM)] == ["New Workspace"]
        assert create.get_state_set().contains(Atspi.StateType.SENSITIVE) == connected
        desktop.chord(1)
        wait(lambda: not showing(Atspi.Role.MENU_ITEM, "New Workspace"), "closed workspace heading menu")
    local = showing(Atspi.Role.GROUPING, "Local")[0]
    desktop.move_to(*centre(local))
    desktop.click()
    assert not showing(Atspi.Role.PUSH_BUTTON, "Local"), "Local should be a passive row"
    assert not showing(Atspi.Role.DIALOG), "clicking Local opened a dialog"
    desktop.click(0x111)
    wait(lambda: showing(Atspi.Role.MENU_ITEM, "Restart Server…"), "local machine menu")
    assert not showing(Atspi.Role.MENU_ITEM, "Server Details…"), "Connected machine offers diagnostics"
    desktop.chord(1)
    wait(lambda: not showing(Atspi.Role.MENU_ITEM, "Restart Server…"), "closed local menu")

    remote = showing(Atspi.Role.GROUPING, "Offline fixture")[0]
    # The machine status and group heading both have the same visible text.
    status = wait(lambda: sorted(showing(Atspi.Role.LABEL, "Server unavailable"),
                                 key=lambda node: box(node).y), "status label")[-1]
    r = box(remote)
    sx, sy = centre(status)
    def hover(x, y):
        desktop.move_to(x, y)
        time.sleep(.4)
        return wait(desktop.frame, "machine row hover")[1]
    first = hover(dx + r.x + 12, sy)
    second = hover(sx, sy)
    # An unoccupied pixel between the text baseline and button edge shares the row fill.
    status_box = box(status)
    area = (dx + status_box.x + 5, sy - 9, dx + status_box.x + 15, sy - 7)
    assert ImageChops.difference(first.crop(area), second.crop(area)).getbbox() is None, "Nested hover background"
    desktop.click()
    wait(lambda: showing(Atspi.Role.DIALOG, "Server Details"), "remote details from status click")
    assert Atspi.Action.do_action(showing(Atspi.Role.PUSH_BUTTON, "Cancel")[0], 0)
    wait(lambda: not showing(Atspi.Role.DIALOG, "Server Details"), "closed remote details")
    px, py = centre(remote)
    before_menu = hover(px, py)
    desktop.click(0x111)
    details = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Server Details…"), "failed inspection menu")[0]
    time.sleep(.2)
    with_menu = wait(desktop.frame, "upward machine menu")[1]
    # The last machine is near the bottom of the window. Its menu should
    # cover the area above the cursor and leave the area below it untouched.
    changes = ImageChops.difference(before_menu, with_menu).convert("L")
    def menu_pixels(top, bottom):
        area = (px + 12, py + top, px + 112, py + bottom)
        return sum(changes.crop(area).histogram()[40:])
    with_menu.save(output / "machine-menu-open.png")
    # Menu and sidebar use the same background. Look for its rendered
    # item labels across several rows so gaps between labels do not count.
    # Opening the menu can clear the machine button's keyboard focus ring.
    # Compare outside the source row to measure the menu's position.
    below_row = dy + r.y + r.height - py + 2
    above, below = menu_pixels(-230, -50), menu_pixels(below_row, below_row + 30)
    assert above > 100 and below < 10, ("machine menu should open upward", px, py, above, below)
    desktop.move_to(px + 350, py - 130)
    time.sleep(.3)
    assert showing(Atspi.Role.MENU_ITEM, "Server Details…"), "pointer exit dismissed the machine menu"
    assert Atspi.Action.do_action(details, 0)
    retry = wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Retry"), "diagnostic actions")[0]
    wait(lambda: any("SSH inspection or server action failed" in node.get_name() for node in showing(Atspi.Role.LABEL)),
         "remote setup error from SSH")
    close = max(showing(Atspi.Role.PUSH_BUTTON, "Cancel"), key=lambda b: box(b).y)
    c, t = box(close), box(retry)
    assert c.x + c.width <= t.x and abs(c.y - t.y) <= 2, "Cancel and Retry should share a footer"
    wait(desktop.frame, "server details dialog")[1].save(output / "server-details.png")
    assert Atspi.Action.do_action(close, 0)
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Retry"), "dismissed server details")
