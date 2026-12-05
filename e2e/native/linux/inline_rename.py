"""Check inline rename using physical pointer and keyboard events in Mutter."""
import time

from measure_terminal import Atspi, wait


def check_rename(desktop, showing, origin, cli):
    dx, dy = origin

    def find(role, name):
        return wait(lambda: showing(role, name), name)[0]

    def bounds(widget):
        return widget.get_extents(Atspi.CoordType.WINDOW)

    def click(widget, count=1, button=0x110):
        box = bounds(widget)
        desktop.move_to(dx + box.x + box.width / 2, dy + box.y + box.height / 2)
        for i in range(count):
            if i:
                time.sleep(.06)
            desktop.click(button)

    def row(name):
        return find(Atspi.Role.LIST_ITEM, name)

    def tab(name):
        return find(Atspi.Role.PUSH_BUTTON, name)

    def edit(name):
        fields = wait(lambda: showing(Atspi.Role.TEXT, name), f"inline {name} field")
        assert len(fields) == 1, f"{len(fields)} simultaneous {name} fields"
        return fields[0]

    def closed(name):
        wait(lambda: not showing(Atspi.Role.TEXT, name), f"{name} editor to close")

    def type_name(value):
        field = (showing(Atspi.Role.TEXT, "Workspace name") or showing(Atspi.Role.TEXT, "Tab name"))[0]
        desktop.chord(29, 30)  # Ctrl+A
        wait(lambda: Atspi.Text.get_n_selections(field) == 1, "select-all in the rename editor", 2)
        keys = dict(zip("qwertyuiopasdfghjklzxcvbnm",
                        [*range(16, 26), *range(30, 39), *range(44, 51)]))
        for char in value:
            desktop.chord(*([42] if char.isupper() else []), keys[char.lower()])
        wait(lambda: Atspi.Text.get_text(field, 0, -1) == value, f"{value} in the editor")

    def positions(names):
        boxes = [bounds(row(name)) for name in names]
        return [(box.y, box.height) for box in boxes]

    def state():
        return cli("workspace", "list")["State"]["workspaces"]

    names = ["project", "Maple", "Birch"]
    before = positions(names)
    auto_name = next(w.get("auto_name") for w in state() if w["name"] == "project")
    click(row("project"), 2)
    edit("Workspace name")
    assert positions(names) == before, "Starting a workspace rename displaced a row"

    click(row("Maple"), 2)
    field = edit("Workspace name")
    assert Atspi.Text.get_text(field, 0, -1) == "Maple"
    assert Atspi.Text.get_n_selections(field) == 1
    assert next(w.get("auto_name") for w in state() if w["name"] == "project") == auto_name
    assert positions(names) == before, "Starting a worktree rename displaced a row"
    r = bounds(row("Maple"))
    desktop.move_to(dx + r.x + r.width * .7, dy + r.y + r.height * .4)
    desktop.click()
    edit("Workspace name")
    type_name("oak")
    # Blank sidebar space is deliberately not a focusable control.
    last = bounds(row("Birch"))
    desktop.move_to(dx + last.x + 20, dy + last.y + last.height + 18)
    desktop.click()
    closed("Workspace name")
    wait(lambda: any(w["name"] == "oak" for w in state()), "worktree rename saved on click-away")
    assert positions(["project", "oak", "Birch"]) == before

    click(row("oak"), 2)
    edit("Workspace name")
    type_name("discard")
    desktop.chord(1)  # Escape
    closed("Workspace name")
    assert any(w["name"] == "oak" for w in state())
    click(row("oak"), 2)
    edit("Workspace name")
    type_name("Maple")
    desktop.chord(28)  # Enter
    closed("Workspace name")
    row("Maple")

    workspace = next(w for w in state() if w["name"] == "Maple")
    cli("tab", "new", "--workspace", workspace["id"])
    first, second = "Tab 1", "Tab 2"
    # A single click selects the second tab. Two clicks on the first must
    # select it and edit its name without changing the strip height.
    click(tab(second))
    closed("Tab name")
    first_button = tab(first)
    original = bounds(first_button)
    click(first_button, 2)
    field = edit("Tab name")
    assert Atspi.Text.get_text(field, 0, -1) == first
    current = bounds(tab(first))
    assert (current.y, current.height) == (original.y, original.height)
    type_name("shell")
    click(find(Atspi.Role.TEXT, "Terminal"))
    closed("Tab name")
    tab("shell")
    wait(lambda: any(t["name"] == "shell" for w in state() for t in w["tabs"]), "saved tab name")
    wait(lambda: any(w.get_state_set().contains(Atspi.StateType.FOCUSED)
                     for w in showing(Atspi.Role.TEXT, "Terminal")), "clicked terminal focus")

    click(tab("shell"), 2)
    edit("Tab name")
    type_name("discard")
    desktop.chord(1)
    closed("Tab name")
    anchor = tab("shell")
    pill = bounds(anchor)
    click(anchor, button=0x111)
    item = bounds(find(Atspi.Role.MENU_ITEM, "Rename"))
    # The native popover opens below the press. Its AT-SPI window origin
    # differs from the main window's, so use its row height at that anchor.
    desktop.move_to(dx + pill.x + pill.width / 2,
                    dy + pill.y + pill.height / 2 + item.height * .75)
    desktop.click()
    edit("Tab name")
    type_name("tools")
    desktop.chord(28)
    closed("Tab name")
    click(tab("tools"), 2)
    edit("Tab name")
    type_name("one")
    click(tab(second), 2)
    field = edit("Tab name")
    assert Atspi.Text.get_text(field, 0, -1) == second
    tab("one")
    assert field.get_state_set().contains(Atspi.StateType.FOCUSED)
    desktop.chord(1)
    closed("Tab name")
    click(tab(second), button=0x112)
    wait(lambda: not showing(Atspi.Role.PUSH_BUTTON, second), "second tab to close")
    project = row("project")
    click(project)
    wait(lambda: project.get_state_set().contains(Atspi.StateType.SELECTED), "project selection")
    tab(first)
    wait(lambda: any(w.get_state_set().contains(Atspi.StateType.FOCUSED)
                     for w in showing(Atspi.Role.TEXT, "Terminal")), "project terminal focus")
