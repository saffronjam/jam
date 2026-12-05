"""Check the GTK settings layout, model availability, and keyboard-opened palette."""
import time

from measure_terminal import Atspi, wait


def check_settings(desktop, showing, origin, output):
    dx, dy = origin

    def button(name):
        return wait(lambda: showing(Atspi.Role.PUSH_BUTTON, name), name)[0]

    def click(widget):
        r = rect(widget)
        desktop.move_to(dx + r.x + r.width / 2, dy + r.y + r.height / 2)
        desktop.click()

    def rect(widget):
        return widget.get_extents(Atspi.CoordType.WINDOW)

    def capture(name):
        time.sleep(.28)
        frame = wait(desktop.frame, name)[1]
        frame.save(output / (name + ".png"))
        return frame

    desktop.chord(29, 42, 25)  # Ctrl+Shift+P
    wait(lambda: showing(Atspi.Role.TEXT, "Search commands, workspaces, tabs, and panes"), "palette search")
    frame = capture("keyboard-palette")
    # A focus outline used to run down both sides of the keyboard-opened sheet.
    # Compare against the selection fill and both Midnight accent colors.
    colors = [(40, 93, 177), (139, 181, 242), (52, 79, 118)]
    for edge in (frame.width // 2 - 225, frame.width // 2 + 225):
        for x in range(edge - 3, edge + 4):
            column = [frame.getpixel((x, y)) for y in range(frame.height // 2 - 100, frame.height // 2 + 100)]
            assert all(sum(max(abs(a-b) for a,b in zip(pixel, color)) < 4 for pixel in column) < 70
                       for color in colors), "Palette has an accent-colored outer outline"
    desktop.chord(1)
    click(button("Settings"))
    click(button("Agents"))
    def aligned_footer():
        cancel, save = rect(button("Cancel")), rect(button("Save"))
        if cancel.width > 0 and save.width > 0 and abs(cancel.y - save.y) <= 1 and cancel.x + cancel.width <= save.x:
            return save
        return None

    save = wait(aligned_footer, "aligned Cancel and Save buttons after the dialog opens")
    assert rect(button("Tasks and Agents")).y > rect(button("Keyboard")).y + 60
    assert rect(button("Settings File")).y > rect(button("Tasks and Agents")).y
    assert save.y > rect(button("Tasks and Agents")).y - 10
    capture("settings-agents")
    agent = wait(lambda: showing(getattr(Atspi.Role, "SWITCH", Atspi.Role.TOGGLE_BUTTON), "Claude") or
                 showing(Atspi.Role.TOGGLE_BUTTON, "Claude") or
                 showing(Atspi.Role.CHECK_BOX, "Claude"), "Claude switch")[0]
    original = agent.get_state_set().contains(Atspi.StateType.CHECKED)
    click(agent)
    wait(lambda: agent.get_state_set().contains(Atspi.StateType.CHECKED) != original, "agent toggle")
    click(button("Tasks and Agents"))
    assert button("Done") and not showing(Atspi.Role.PUSH_BUTTON, "Save")
    click(button("Coordination"))
    names = ("Coordinator model", "Worker model", "Reviewer model", "Complex work model")
    entries = [rect(wait(lambda: showing(Atspi.Role.TEXT, name), name)[0]) for name in names]
    assert len({(r.x, r.width) for r in entries}) == 1, [(r.x, r.width) for r in entries]
    click(button("Models on"))
    capture("settings-models")
    options = wait(lambda: showing(Atspi.Role.RADIO_MENU_ITEM, "Offline fixture") or
                   showing(Atspi.Role.MENU_ITEM, "Offline fixture"), "offline model host")
    assert not options[0].get_state_set().contains(Atspi.StateType.SENSITIVE)
    desktop.chord(1)
    click(button("Cancel"))
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, "Settings File"), "settings dismissed")


    def choose(name):
        options = wait(lambda: showing(Atspi.Role.TOGGLE_BUTTON, name) or
                       showing(Atspi.Role.PUSH_BUTTON, name) or
                       showing(Atspi.Role.RADIO_BUTTON, name), name)
        click(options[0])

    def has_color(color):
        frame = desktop.frame()
        if not frame:
            return False
        return sum(n for n, rgb in frame[1].convert("RGB").getcolors(frame[1].width * frame[1].height)
                   if rgb == color) > 4000

    click(button("Settings"))
    click(button("Appearance"))
    choose("Dark")
    choose("Afterglow")
    wait(lambda: has_color((25, 21, 42)), "live Afterglow window background")
    click(button("Cancel"))
    wait(lambda: not has_color((25, 21, 42)), "Cancel restores window background")
    click(button("Settings"))
    click(button("Appearance"))
    choose("Dark")
    choose("Night Owl")
    click(button("Save"))
    wait(lambda: has_color((8, 8, 8)), "saved Night Owl terminal surface")
    click(button("Settings"))
    click(button("Appearance"))
    choose("Midnight")
    click(button("Save"))
    wait(lambda: has_color((11, 14, 21)), "saved Midnight terminal surface")

    project = showing(Atspi.Role.LIST_ITEM, "project")[0]
    row = rect(project)
    desktop.move_to(dx + row.x + row.width / 2, dy + row.y + row.height / 2)
    desktop.click(0x111)
    add = wait(lambda: showing(Atspi.Role.MENU_ITEM, "Add Coordinator"), "coordinator submenu")[0]
    assert Atspi.Action.do_action(add, 0)
    wait(lambda: showing(Atspi.Role.MENU_ITEM, "Claude") and showing(Atspi.Role.MENU_ITEM, "Codex"),
         "coordinator providers")
    capture("coordinator-submenu")
    desktop.chord(1)
    if showing(Atspi.Role.MENU_ITEM, "Add Coordinator"):
        desktop.chord(1)
