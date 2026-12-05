"""Check the visual result of a sustained pointer hover on a private display."""
import time

from PIL import ImageChops
from measure_terminal import Atspi, wait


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
    desktop.move_to(x, y)
    time.sleep(1.4)
    after = wait(desktop.frame, "hovered pane header")[1]
    after.crop((x - 130, y - 25, x + 40, y + 90)).save(output / "pane-close-hover.png")
    below = ImageChops.difference(before.crop(area), after.crop(area))
    assert sum(n for n, rgb in below.getcolors(below.width * below.height) if max(rgb) > 18) < 50, "Close tooltip appeared"
    # The pointer occupies the centre and lower right. Measure the upper and
    # left arcs independently of the compositor's cursor sprite.
    patch = ImageChops.difference(before, after)
    def changed(px, py):
        return max(patch.getpixel((px, py))) > 3
    assert any(changed(x - 5, py) for py in range(y - 8, y)), "Missing close hover feedback"
    assert not any(changed(x - 3, py) for py in range(y - 15, y - 10)), "Full-height close highlight"
    desktop.move_to(1, 1)


def check_machines(desktop, showing, origin, output):
    dx, dy = origin
    def box(node):
        return node.get_extents(Atspi.CoordType.WINDOW)
    def centre(node):
        r = box(node)
        return dx + r.x + r.width // 2, dy + r.y + r.height // 2
    local = showing(Atspi.Role.GROUPING, "Local")[0]
    desktop.move_to(*centre(local))
    desktop.click(0x111)
    wait(lambda: showing(Atspi.Role.MENU_ITEM, "Restart Server…"), "local machine menu")
    assert not showing(Atspi.Role.MENU_ITEM, "Server Details…"), "Connected machine offers diagnostics"
    desktop.chord(1)
    wait(lambda: not showing(Atspi.Role.MENU_ITEM, "Restart Server…"), "closed local menu")

    remote = showing(Atspi.Role.GROUPING, "Offline fixture")[0]
    # The machine status and group heading both have the same visible text.
    status = wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Server unavailable"), "status button")[0]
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
    desktop.move_to(*centre(remote))
    desktop.click(0x111)
    details = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Server Details…"), "failed inspection menu")[0]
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
