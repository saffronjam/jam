"""Check the two notification surfaces against a real startup failure and terminal copy."""
import time

from measure_terminal import Atspi, wait


def check_toasts(desktop, showing, rect, daemon_link, installed_daemon):
    def button(name):
        return wait(lambda: showing(Atspi.Role.PUSH_BUTTON, name), name)[0]

    dismiss = button("Dismiss warning")
    window = rect(showing(Atspi.Role.FRAME)[0])
    bounds = rect(dismiss)
    assert bounds.x > window.width / 2 and bounds.y > window.height / 2, bounds
    # Measure the actual warning glyph against the first row. The footer and
    # expanded details must never change its vertical alignment.
    text = wait(lambda: showing(Atspi.Role.LABEL, "Could not open the local session."),
                "warning summary")[0]
    def warning_centered():
        sample = desktop.frame()
        if not sample:
            return False
        frame = sample[1]
        dx, dy = (frame.width - window.width) // 2, (frame.height - window.height) // 2
        summary = rect(text)
        left = dx + summary.x
        top = dy + summary.y
        # Wayland window-relative accessibility coordinates exclude the
        # compositor's shadow. Match the two glyph runs in the same frame.
        pixels = frame.crop((left - 40, top - 8, left + 150, top + summary.height + 24)).convert("RGB")
        def is_gold(color):
            red, green, blue = color
            return red > 100 and green > 65 and min(red, green) > blue + 35
        gold = [(x, y) for y in range(pixels.height) for x in range(70)
                if is_gold(pixels.getpixel((x, y)))]
        if not gold:
            return False
        icon_right = max(x for x, _ in gold)
        icon_rows = [y for _, y in gold]
        background = pixels.getpixel((icon_right + 2, max(icon_rows)))
        def contrasts(point):
            return max(abs(a - b) for a, b in zip(background, pixels.getpixel(point))) > 75
        text_rows = [y for y in range(max(0, min(icon_rows) - 12), min(pixels.height, max(icon_rows) + 13))
                     if any(contrasts((x, y)) for x in range(icon_right + 4, icon_right + 100))]
        if text_rows and abs(min(icon_rows) + max(icon_rows) - min(text_rows) - max(text_rows)) <= 5:
            frame.save(desktop.output / "warning-toast.png")
            return True
        return False
    wait(warning_centered, "warning icon centered vertically beside its message")
    assert Atspi.Action.do_action(button("Details"), 0)
    wait(lambda: showing(Atspi.Role.PUSH_BUTTON, "Less"), "expanded startup diagnostic")
    time.sleep(8.25)
    assert showing(Atspi.Role.PUSH_BUTTON, "Copy"), "Expanded warning timed out"
    daemon_link.symlink_to(installed_daemon)
    assert Atspi.Action.do_action(button("Retry"), 0)
    terminal = wait(lambda: showing(Atspi.Role.TEXT, "Terminal"), "retried session")[0]
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Dismiss warning"), "warning cleared")

    image = wait(desktop.frame, "terminal frame")[1]
    dx = (image.width - window.width) // 2
    dy = (image.height - window.height) // 2
    bounds = rect(terminal)
    desktop.move_to(dx + bounds.x + 80, dy + bounds.y + 60)
    desktop.click()
    desktop.type_command(r"printf '\033[2J\033[HTOASTCOPY\n'")
    wait(lambda: Atspi.Text.get_text(terminal, 0, -1).startswith("TOASTCOPY"), "rendered selection target")
    desktop.move_to(dx + bounds.x + 3, dy + bounds.y + 8)
    desktop.pointer_button(0x110, True)
    desktop.move_to(dx + bounds.x + 130, dy + bounds.y + 8)
    desktop.pointer_button(0x110, False)
    toast = wait(lambda: showing(Atspi.Role.LABEL, "Copied to clipboard"), "copy confirmation")[0]
    bounds = rect(toast)
    pane = rect(terminal)
    assert abs(bounds.x + bounds.width / 2 - (pane.x + pane.width / 2)) < 25, bounds
    assert bounds.y > window.height - 80, bounds
    wait(lambda: not showing(Atspi.Role.LABEL, "Copied to clipboard"), "copy confirmation expiry", 4)
