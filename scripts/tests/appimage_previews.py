"""Exercise the installed preview widgets and inspect what the packaged client draws."""
import shutil
import subprocess

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib
from PIL import Image, ImageGrab

from installed_app import ROOT, wait_for


def find(predicate, root=None):
    # Dispatch accessibility updates from both GTK and WebKit's child process.
    context = GLib.MainContext.default()
    while context.pending():
        context.iteration(False)
    nodes = [root if root is not None else Atspi.get_desktop(0)]
    while nodes:
        node = nodes.pop()
        if node is None:
            continue
        try:
            if predicate(node):
                return node
            nodes.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
        except GLib.Error:
            continue
    return None


def verify(profile, process, pane, *, sandbox_unavailable=False):
    for path in ("README.md", "assets/jam-logo.svg", "docs/images/hero.png"):
        target = profile.repo / path
        target.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(ROOT / path, target)
    python = 'def answer():\n    return "forty two"  # comment\n'
    (profile.repo / "example.py").write_text("# previous content\n")
    profile.git("add", "example.py")
    profile.git("-c", "user.name=Preview", "-c", "user.email=preview@example.test",
                "-c", "commit.gpgSign=false", "commit", "-m", "Original source", "--", "example.py")
    (profile.repo / "example.py").write_text(python)
    tool = shutil.which("xdotool")
    window = subprocess.check_output([tool, "search", "--onlyvisible", "--class", "jam"],
                                     env=profile.env, text=True).splitlines()[-1]

    def visible(role, name):
        return find(lambda n: n.get_role() == role and n.get_name() == name
                    and n.get_state_set().contains(Atspi.StateType.SHOWING))

    def click(name, root=None):
        btn = wait_for(process, name, lambda: find(lambda n: n.get_name() == name
                       and n.get_state_set().contains(Atspi.StateType.SHOWING)
                       and n.get_n_actions() > 0, root))
        assert Atspi.Action.do_action(btn, 0), name
        if name == "Close preview" and root is None:
            wait_for(process, "drawer closed", lambda: visible(Atspi.Role.PUSH_BUTTON, name) is None)

    def open_file(path):
        cmd = f"printf '\\033[2J\\033[H%s\\n' './{path}'\r"
        profile.call("pane", "send", "--pane", pane, "--text", cmd)
        def rendered_path():
            terminal = visible(Atspi.Role.TEXT, "Terminal")
            if terminal is not None and Atspi.Text.get_text(terminal, 0, -1).partition("\n")[0].strip() == "./" + path:
                return terminal
            return None

        # The daemon can acknowledge input before GTK redraws the terminal link.
        terminal = wait_for(process, f"terminal displaying {path}", rendered_path)
        bounds = terminal.get_extents(Atspi.CoordType.WINDOW)
        subprocess.run([tool, "mousemove", "--window", window, str(bounds.x + 24), str(bounds.y + 8),
                        "keydown", "Control_L", "click", "1", "keyup", "Control_L"], env=profile.env, check=True)

    def grab():
        return ImageGrab.grab(xdisplay=profile.env["DISPLAY"]).convert("RGB")

    open_file("example.py")

    def highlighted():
        source = visible(Atspi.Role.TEXT, "File source")
        if source is None:
            return False
        for token in ("def", '"forty two"', "# comment"):
            start = python.index(token)
            attrs, low, high = Atspi.Text.get_attribute_run(source, start, False)
            if "fg-color" not in attrs or (low, high) != (start, start + len(token)):
                return False
        # GTK 4.14 rounds accessible RGB values to black. Check the actual string ink.
        geometry = subprocess.check_output([tool, "getwindowgeometry", "--shell", window],
                                           env=profile.env, text=True)
        origin = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
        rect = source.get_extents(Atspi.CoordType.WINDOW)
        x, y = int(origin["X"]) + rect.x, int(origin["Y"]) + rect.y
        pixels = grab().crop((x, y, x + rect.width, y + min(100, rect.height))).getcolors(100000)
        return any(count >= 2 and max(abs(a - b) for a, b in zip(color, ink)) <= 10
                   for count, color in pixels for ink in ((48, 100, 52), (158, 205, 165)))

    wait_for(process, "highlighted Python keyword, string and comment", highlighted)
    click("Close preview")

    def frame(cyan):
        colors = grab().resize((240, 160)).getcolors(38400)
        return any(count > 100 and b > 200 and ((g > 200 and r < 50) if cyan else
                   (r > 200 and g < 50)) for count, (r, g, b) in colors)

    magenta = Image.new("RGB", (192, 108), "#ff00ff")
    for ext in ("png", "jpg", "tiff", "bmp", "webp"):
        path = f"picture.{ext}"
        magenta.save(profile.repo / path)
        open_file(path)
        wait_for(process, f"decoded {ext} image", lambda: frame(False))
        click("Close preview")

    for path in ("still.heic", "still.avif"):
        shutil.copyfile(ROOT / "e2e/fixtures/media" / path, profile.repo / path)
        open_file(path)
        wait_for(process, f"decoded {path} image", lambda: frame(False))
        click("Close preview")

    magenta.save(profile.repo / "animated.gif", save_all=True, duration=350, loop=0,
                 append_images=[Image.new("RGB", magenta.size, "#00ffff")])
    open_file("animated.gif")
    wait_for(process, "first GIF frame", lambda: frame(False))
    wait_for(process, "animated GIF frame", lambda: frame(True))
    click("Close preview")

    for ext in ("mp4", "webm"):
        shutil.copyfile(ROOT / f"e2e/fixtures/media/progress.{ext}", profile.repo / f"clip.{ext}")
        open_file(f"clip.{ext}")
        wait_for(process, f"decoded {ext} movie poster", lambda: frame(False))
        click("Play")
        wait_for(process, f"second {ext} movie frame", lambda: frame(True))
        click("Close preview")

    open_file("README.md")
    if sandbox_unavailable:
        raw = wait_for(process, "Markdown source without a renderer", lambda: visible(Atspi.Role.TEXT, "File source"))
        assert '<img src="assets/jam-logo.svg"' in Atspi.Text.get_text(raw, 0, -1)
        formatted = wait_for(process, "disabled Formatted tab", lambda: visible(Atspi.Role.PAGE_TAB, "Formatted"))
        assert not formatted.get_state_set().contains(Atspi.StateType.SENSITIVE)
        assert "renderer unavailable" in formatted.get_description().lower()
        click("Close preview")
        click("Settings")
        click("Integrations")
        reason = "Preview renderer unavailable on this desktop"
        for feature in ("HTML", "Formatted Markdown", "Mermaid diagrams"):
            def unavailable():
                row = find(lambda n: n.get_name() == feature
                           and n.get_state_set().contains(Atspi.StateType.SHOWING))
                while row and row.get_role() != Atspi.Role.LIST_ITEM:
                    row = row.get_parent()
                return row and find(lambda n: n.get_name() == reason, row)

            wait_for(process, feature + " unavailable in Settings", unavailable)
        click("Cancel")
        wait_for(process, "Settings dismissed", lambda: visible(Atspi.Role.PUSH_BUTTON, "Cancel") is None)
        open_file("example.py")
        click("Show Git changes")
        wait_for(process, "comparison unavailable", lambda: visible(Atspi.Role.LABEL, reason))
        return

    wait_for(process, "rendered HTML heading", lambda: visible(Atspi.Role.HEADING, "Jam"))
    for name in ("Jam", "Jam with split terminals, a coordinator, and a worktree"):
        wait_for(process, name, lambda: visible(Atspi.Role.IMAGE, name))
    click("Raw")
    raw = wait_for(process, "original Markdown", lambda: visible(Atspi.Role.TEXT, "File source"))
    assert '<img src="assets/jam-logo.svg"' in Atspi.Text.get_text(raw, 0, -1)
    click("Formatted")
    wait_for(process, "restored Markdown", lambda: visible(Atspi.Role.HEADING, "Jam"))
    click("Close preview")

    # Subpixel stripes should average to one color when a large image is reduced.
    stripe = bytes((236, 214, 222)) + bytes((26, 74, 222)) * 6
    pattern = Image.frombytes("RGB", (3584, 1), stripe * 512)
    pattern.resize((3584, 1024), Image.Resampling.NEAREST).save(profile.repo / "stripes.png")
    (profile.repo / "scale.md").write_text('<img src="stripes.png" width="240" alt="Stripes">')
    open_file("scale.md")
    def filtered_stripes():
        colors = grab().getcolors(1000000)
        return sum(count for count, (r, g, b) in colors
                   if abs(b - 222) < 3 and abs(r - 56) < 12 and abs(g - 94) < 9) > 10000

    wait_for(process, "antialiased Markdown image", filtered_stripes)
    click("Close preview")

    # Exercise containment on the pane host, including canonical symlink targets.
    docs = profile.repo / "guide"
    docs.mkdir()
    (docs / "escape.svg").symlink_to("../assets/jam-logo.svg")
    (docs / "links.md").write_text(
        '# Link fixture\n\n![Outside resource](escape.svg)\n\n[Next document](next%20page.md)\n'
    )
    (docs / "next page.md").write_text("# Linked document\n")
    open_file("guide/links.md")
    wait_for(process, "blocked image falls back to alt text", lambda:
             find(lambda n: n.get_role() == Atspi.Role.PARAGRAPH and
                  "Outside resource" in Atspi.Text.get_text(n, 0, -1)))
    click("Next document")
    wait_for(process, "linked document in drawer", lambda: visible(Atspi.Role.HEADING, "Linked document"))
    click("Close preview")

    open_file("example.py")
    click("Show Git changes")
    def dialog():
        return find(lambda n: n.get_role() == Atspi.Role.DIALOG
                    and n.get_state_set().contains(Atspi.StateType.SHOWING))

    modal = wait_for(process, "comparison dialog", dialog)
    for label in ("HEAD", "Working Tree"):
        wait_for(process, f"comparison column {label}", lambda: find(
            lambda n: n.get_name() == label or
            ("Text" in n.get_interfaces() and Atspi.Text.get_text(n, 0, -1) == label), modal))
    click("Close preview", modal)
    wait_for(process, "comparison dismissed", lambda: dialog() is None)
    click("Close preview")
