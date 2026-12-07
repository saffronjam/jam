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
    assert abs(bounds.x + bounds.width / 2 - window.width / 2) < 25, bounds
    assert bounds.y > window.height - 80, bounds
    wait(lambda: not showing(Atspi.Role.LABEL, "Copied to clipboard"), "copy confirmation expiry", 4)
