"""Run one catalog case inside the reference container, including its private display."""
import ctypes
from ctypes import byref, c_uint, c_int, c_ulong, c_char_p, POINTER
import json
import os
from pathlib import Path
import subprocess
import time

from PIL import ImageGrab
from scene import HOME_DIR, PROJECT, STATE, jam, prepare_project, prepare_scene

SCALE = 2


def wait_for(probe, label, timeout=8):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = probe()
        if result:
            return result
        time.sleep(.07)
    raise RuntimeError(f"Timed out waiting for {label}")


class Controls:
    def __init__(self):
        import pyatspi
        self.atspi = pyatspi
        self.root = pyatspi.Registry.getDesktop(0)
        self.x = ctypes.CDLL("libX11.so.6")
        self.test = ctypes.CDLL("libXtst.so.6")
        self.x.XOpenDisplay.restype = ctypes.c_void_p
        self.display = ctypes.c_void_p(wait_for(lambda: self.x.XOpenDisplay(None), "private X display"))
        self.move(1, 1)

    def fix_viewport(self):
        # GTK delegates header-bar moves to an EWMH window manager when one is
        # advertised. Our private display has one fixed viewport and ignores those requests.
        x, display = self.x, self.display
        root = x.XDefaultRootWindow(display)
        check = x.XCreateSimpleWindow(display, root, -1, -1, 1, 1, 0, 0, 0)
        def atom(name):
            return x.XInternAtom(display, name.encode(), 0)
        def set_value(window, key, kind, value):
            data = (c_ulong * 1)(value)
            x.XChangeProperty(display, window, atom(key), atom(kind), 32, 0, data, 1)
        set_value(root, "_NET_SUPPORTING_WM_CHECK", "WINDOW", check)
        set_value(check, "_NET_SUPPORTING_WM_CHECK", "WINDOW", check)
        set_value(root, "_NET_SUPPORTED", "ATOM", atom("_NET_WM_MOVERESIZE"))
        x.XSync(display, 0)

    def window(self, title):
        root = self.x.XDefaultRootWindow(self.display)
        root_out, parent, children, count = c_ulong(), c_ulong(), POINTER(c_ulong)(), c_uint()
        self.x.XQueryTree(self.display, root, byref(root_out), byref(parent), byref(children), byref(count))
        try:
            for wid in reversed(children[:count.value]):
                name = c_char_p()
                if self.x.XFetchName(self.display, wid, byref(name)):
                    match = name.value.decode(errors="replace") == title
                    self.x.XFree(name)
                    if match:
                        attributes = (c_int * 80)()
                        self.x.XGetWindowAttributes(self.display, wid, byref(attributes))
                        if attributes[2] > 100 and attributes[3] > 60:
                            return wid
        finally:
            self.x.XFree(children)
        return None

    def focus(self, title, screen=None):
        wid = wait_for(lambda: self.window(title), title)
        if screen:
            root, x, y = c_ulong(), c_int(), c_int()
            w, h, border, depth = c_uint(), c_uint(), c_uint(), c_uint()
            self.x.XGetGeometry(self.display, wid, byref(root), byref(x), byref(y),
                                byref(w), byref(h), byref(border), byref(depth))
            self.x.XMoveWindow(self.display, wid, (screen[0]-w.value)//2, (screen[1]-h.value)//2)
        self.x.XSetInputFocus(self.display, wid, 2, 0)
        self.x.XSync(self.display, 0)

    def nodes(self, root=None):
        def walk(node):
            try:
                yield node
                for child in node:
                    if child is not None:
                        yield from walk(child)
            except (RuntimeError, LookupError):
                return
        return walk(self.root if root is None else root)

    def find(self, name, role=None, sensitive=False, root=None):
        for node in self.nodes(root):
            if node.name == name and (not role or node.getRoleName() == role):
                state = node.getState()
                if state.contains(self.atspi.STATE_SHOWING) and (not sensitive or state.contains(self.atspi.STATE_SENSITIVE)):
                    return node
        return None

    def element(self, name, role=None, sensitive=False, root=None):
        return wait_for(lambda: self.find(name, role, sensitive, root), f"{role or 'control'} {name!r}")

    def center(self, node):
        # GTK gives coordinates inside the client-side frame. Its X11 shadow inset is 10 logical pixels.
        rect = node.queryComponent().getExtents(self.atspi.XY_WINDOW)
        return (int((rect.x + rect.width / 2 + 10) * SCALE), int((rect.y + rect.height / 2 + 10) * SCALE))

    def move(self, x, y):
        self.test.XTestFakeMotionEvent(self.display, -1, x, y, 0)
        self.x.XSync(self.display, 0)

    def button(self, button, pressed):
        self.test.XTestFakeButtonEvent(self.display, button, pressed, 0)
        self.x.XSync(self.display, 0)

    def click_at(self, x, y, button=1):
        self.move(x, y)
        self.button(button, True)
        self.button(button, False)

    def click(self, name, button=1, role=None):
        node = self.element(name, role)
        if button == 1:
            try:
                action = node.queryAction()
                if action.nActions and action.doAction(0):
                    return
            except NotImplementedError:
                pass
        self.click_at(*self.center(node), button)

    def type(self, text):
        for c in text:
            sym = self.x.XStringToKeysym(c.encode())
            code = self.x.XKeysymToKeycode(self.display, sym)
            self.test.XTestFakeKeyEvent(self.display, code, True, 0)
            self.test.XTestFakeKeyEvent(self.display, code, False, 0)
        self.x.XSync(self.display, 0)

    def tree(self):
        values = []
        for n in self.nodes():
            if n.name and n.getState().contains(self.atspi.STATE_SHOWING):
                values.append((n.getRoleName(), n.name[:90], self.center(n) if n.getRoleName() not in ("application", "desktop frame") else None))
        return values


def operate(ui, case):
    for action in case["actions"]:
        verb, _, arg = action.partition(" ")
        if verb == "debug":
            ui.element("UI debug mode")
            ui.click_at(*ui.center(ui.element(arg, role="page tab")))
            witness = {"Worktrees": "Lines added", "Panes": "Split pane", "Window": "Sidebar width",
                       "Dialogs": "Dismiss dialog", "Upgrades": "Download %"}[arg]
            ui.element(witness)
            ui.move(1, 1)
        elif verb == "filter-dialogs":
            ui.element("", role="entry").queryEditableText().setTextContents(arg)
            other = "Machines" if arg == "Usage" else "Usage"
            wait_for(lambda: not ui.find(other, role="label"), "filtered dialogs")
            ui.element(arg, role="label")
        elif verb == "scroll-panel":
            page = "Dialogs" if "debug Dialogs" in case["actions"] else "Upgrades"
            panel = ui.element(page, role="panel")
            # Set the GTK adjustment directly. Wheel events past the end animate an edge glow.
            scroll = ui.element("", role="scroll bar", root=panel).queryValue()
            scroll.currentValue = scroll.maximumValue
            # GTK exposes the full content height as maximumValue and clamps at the last page.
            height = panel.queryComponent().getSize()[1]
            wait_for(lambda: 0 < scroll.maximumValue - height <= scroll.currentValue, "end of debug panel")
        elif verb == "collapse-panel":
            ui.click("Collapse controls", role="button")
            ui.element("Expand controls")
        elif verb == "menu":
            names = dict(jam="jam", link="Preview", tab="Development", worktree="terminal-search",
                         coordinator="Coordinator", machine="Local", background="Local")
            name = names[arg]
            role = {"machine": "grouping", "background": "list item", "jam": "list item", "worktree": "list item",
                    "coordinator": "list item"}.get(arg)
            ui.click(name, button=3, role=role)
        elif verb == "submenu":
            ui.click(arg)
        elif verb == "rename-link":
            ui.click("Preview", button=3)
            ui.move(1, 1)  # Keep the chip out of hover while its sheet opens.
            ui.click("Rename…")
            ui.element("Rename preview link")
        elif verb in ("rename-tab", "rename-workspace"):
            ui.click("Development" if verb == "rename-tab" else "jam", button=3, role="button" if verb == "rename-tab" else "list item")
            ui.click("Rename")
        elif verb == "popover":
            ui.click("More preview links" if arg == "links" else "Task progress")
        elif verb == "hover" and arg == "progress":
            ui.move(*ui.center(ui.element("Task progress", role="button")))
        elif verb == "settings":
            witness = {"General": "Automatically check for updates", "Agents": "Enabled integrations",
                       "Appearance": "Midnight", "Keyboard": "Record", "Coordination": "Maximum workers",
                       "Integrations": "Check again"}[arg]
            def selected_page():
                if ui.find(witness):
                    return True
                ui.click(arg, role="button")
                time.sleep(.15)
            wait_for(selected_page, f"Settings page {arg}")
        elif verb == "settings-notice":
            ui.element("Available")
            toggle = ui.element("Allow JavaScript", role="check box")
            ui.click_at(*ui.center(toggle))
            ui.move(1, 1)
            wait_for(lambda: toggle.getState().contains(ui.atspi.STATE_CHECKED), "unsaved draft")
            config = HOME_DIR / ".config/jam/config.toml"
            if arg == "Save error":
                config.parent.chmod(0o500)
                ui.click("Save", role="button")
                ui.element("Could not save settings. Permission denied.")
            elif arg == "Conflict":
                with config.open("a") as file:
                    file.write("copy_on_select = false\n")
                ui.element("Settings changed elsewhere. Reopen Settings before saving.")
            else:
                raise ValueError(f"Unknown settings notice {arg}")
            save = ui.element("Save", role="button")
            if save.getState().contains(ui.atspi.STATE_SENSITIVE) != (arg == "Save error"):
                raise RuntimeError(f"Unexpected Save state for {arg}")
            ui.element("Cancel", role="button", sensitive=True)
        elif verb in ("find", "palette") and arg:
            ui.type(arg)
        elif verb == "warning-details":
            ui.click("Details")
        elif verb == "usage" and arg == "keychain":
            ui.element("Login required")
            if ui.find("Show Claude usage details"):
                raise RuntimeError("Signed-out usage should be a static row")
        elif verb == "usage":
            ui.click("Show " + ("Codex" if arg == "codex" else "Claude") + " usage details")
            ui.element("Done")
        elif verb == "reset-confirm":
            ui.click("Use reset…")
            ui.element("Use free reset")
        elif verb == "upgrade" and arg == "applying":
            ui.element("Upgrade and Restart", sensitive=True)
            ui.click("Upgrade and Restart")
            ui.element("Installing the update and restarting Jam…")
        elif verb == "upgrade" and arg == "staging":
            bar = ui.element("Update download", role="progress bar")
            wait_for(lambda: abs(bar.queryValue().currentValue - .42) < .001, "42% download")
        elif verb == "changes":
            # The fixture supplies sidebar badges immediately. Let the daemon
            # finish resolving the live checkout before requesting its files.
            def ready_checkout():
                root = jam("workspace", "list")["State"]["workspaces"][0]
                return (root.get("context") or {}).get("repository")
            wait_for(ready_checkout, "checkout discovery")
            ui.click("Show workspace changes")
            wait_for(lambda: Path("/tmp/web-ready").exists(), "diff renderer", timeout=15)
            ui.element("Filter files")
            ui.move(1, 1)
        elif verb == "preview-delimiter":
            wait_for(lambda: Path("/tmp/web-ready").exists(), "table renderer", timeout=15)
            ui.click_at(890 * SCALE, 735 * SCALE)
            ui.move(1, 1)
            ui.element("Semicolon")
        elif verb == "preview-find":
            wait_for(lambda: Path("/tmp/web-ready").exists(), "table renderer", timeout=15)
            # WebKit's accessibility coordinates are relative to the document.
            # Click the first data header in the 1200 x 760 reference window.
            ui.click_at(920 * SCALE, 100 * SCALE)
            ui.move(1, 1)
            control = ui.x.XKeysymToKeycode(ui.display, ui.x.XStringToKeysym(b"Control_L"))
            ui.test.XTestFakeKeyEvent(ui.display, control, True, 0)
            ui.type("f")
            ui.test.XTestFakeKeyEvent(ui.display, control, False, 0)
            ui.x.XSync(ui.display, 0)
            ui.element("Find in preview")
            ui.type(arg)
            ui.element("Row 14", role="label")
        elif verb == "preview" and arg in ("expanded", "yaml", "diff", "actual-size", "raw"):
            name = {"expanded": "Expand preview", "yaml": "Expand preview", "diff": "Show Git changes", "actual-size": "100%", "raw": "Raw"}[arg]
            ui.element(name, sensitive=True)
            ui.click(name)
        elif verb in ("tab-drag", "pane-drag"):
            if verb == "tab-drag":
                start = ui.center(ui.element("Development"))
                x, y = ui.center(ui.element("Terminal 2"))
                end = (x + 8 * SCALE, y + 80 * SCALE)
            else:
                start = ui.center(ui.element("zsh"))
                end = (case["width"] * SCALE - 110, case["height"] * SCALE // 2)
            ui.move(*start)
            ui.button(1, True)
            time.sleep(.5)
            # Let the tab reserve its drag sequence before crossing the GTK window-move threshold.
            distance = max(abs(a - b) for a, b in zip(start, end))
            steps = max(12, distance // 7)
            for i in range(1, steps + 1):
                ui.move(*(round(a + (b-a)*i/steps) for a, b in zip(start, end)))
                time.sleep(.018)
        elif verb == "ssh":
            env = dict(os.environ, SSH_ASKPASS_REQUIRE="force", SSH_ASKPASS="/opt/jam/bin/Jam")
            if arg == "trust":
                env["SSH_ASKPASS_PROMPT"] = "confirm"
            subprocess.Popen(["/opt/jam/bin/Jam", "Trust the ED25519 host key for build.example.invalid?\nSHA256:AEhbRR3GSj/UD0l4A1kN5OOju9pztlbHXG2Wk74FadE" if arg == "trust"
                              else "Password for demo@build.example.invalid:"], env=env, stdout=subprocess.DEVNULL)
            ui.element("Trust Host" if arg == "trust" else "Continue")
            ui.focus("SSH Authentication", (case["width"] * SCALE, case["height"] * SCALE))


def verify_state(ui, case):
    key = case["id"]
    witnesses = {
        "upgrades.error": "Failed to upgrade",
        "feedback.settings-warning": "Could not load settings",
        "settings.integrations": "Available",
        "agents.progress-details": "Implement", "chips.overflow-list": "Report 7", "chips.rename": "Rename preview link",
        "feedback.warning-details": "Less", "menus.chip": "Remove Chip", "menus.add-coordinator": "Codex",
        "menus.coordinator": "Close Coordinator", "menus.empty-sidebar": "New Workspace",
        "menus.machine": "Restart Server…", "menus.tab": "Close Tab", "menus.workspace": "Close Workspace",
        "menus.worktree": "Move to Workspace…", "menus.tint-default": "Default", "menus.tint-selected": "Orange",
        "previews.error": "File not found", "previews.unsupported": "This binary file has no preview.",
        "previews.image": "100%", "previews.image-actual-size": "Fit", "usage.reset-confirm": "Use free reset",
        "workspaces.rename-tab": "Tab name", "workspaces.rename-workspace": "Workspace name",
        "workspaces.find": "1/1", "workspaces.find-no-results": "0/0", "workspaces.creation-error": "Retry",
    }
    if key in witnesses:
        ui.element(witnesses[key], role="menu item" if key.startswith("menus.") else None)
    if case["sheet"]:
        wait_for(lambda: any(n.getRoleName() in ("alert", "dialog") and
                             n.getState().contains(ui.atspi.STATE_SHOWING) for n in ui.nodes()), "native dialog")
    if key.startswith("previews."):
        mode = key.split(".")[1]
        marker = {"text": "syntax", "expanded": "syntax", "yaml": "syntax", "raw": "syntax", "diff": "web",
                  "markdown": "web", "html": "web", "csv": "web", "pdf": "web", "video": "video"}.get(mode)
        if marker:
            wait_for(lambda: Path(f"/tmp/{marker}-ready").exists(), f"{mode} renderer", timeout=15)
    if key.startswith("terminals."):
        terminal = ui.element("Terminal", role="text")
        wait_for(lambda: "Ready." in terminal.queryText().getText(0, terminal.queryText().characterCount), "native PTY content")


def verify_rename(ui):
    # Exercise the actual submit handler and daemon once the screenshot of the sheet has been taken.
    entry = ui.element("Name", role="text").queryText()
    original = entry.getText(0, entry.characterCount)
    if original != "Preview":
        raise RuntimeError(f"Expected Preview in the rename field, found {original!r}")
    ui.type("gallery")
    wait_for(lambda: entry.getText(0, entry.characterCount) == "gallery", "typing over the selected chip label")
    Path("/tmp/live-layout").touch()
    ui.click("Rename", role="button")
    ui.element("gallery", role="button")


def main():
    case = json.loads(Path("/output/case.json").read_text())
    width, height = case["width"] * SCALE, case["height"] * SCALE
    os.environ.update(HOME=str(HOME_DIR), XDG_CONFIG_HOME=str(HOME_DIR / ".config"), XDG_RUNTIME_DIR="/tmp/runtime",
                      JAM_STATE_DIR=str(STATE), JAM_SOCKET="/tmp/runtime/jam.sock", JAM_DAEMON="/opt/jam/bin/jamd",
                      SHELL="/driver/terminal.sh", DISPLAY=":77", GDK_BACKEND="x11", GDK_SCALE=str(SCALE),
                      # Partial Cairo repaints can clip the tops of glyphs on a sheet.
                      LANG="C.UTF-8", TZ="UTC", GSK_RENDERER="cairo", GSK_DEBUG="full-redraw",
                      GTK_A11Y="atspi", NO_AT_BRIDGE="0",
                      LP_NUM_THREADS="2", VK_DRIVER_FILES="/usr/share/vulkan/icd.d/lvp_icd.x86_64.json", GSETTINGS_BACKEND="memory", WEBKIT_DISABLE_COMPOSITING_MODE="1",
                      WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS="1")
    Path("/tmp/runtime").mkdir(mode=0o700)
    prepare_project(case)
    xserver = subprocess.Popen(["Xvfb", ":77", "-screen", "0", f"{width}x{height}x24", "-dpi", "96", "-nolisten", "tcp"])
    daemon = subprocess.Popen(["/opt/jam/bin/jamd"], cwd=PROJECT)
    wait_for(lambda: Path("/tmp/runtime/jam.sock").is_socket(), "local daemon")
    prepare_scene(case)
    os.environ.update(DESIGN_SCENE="/tmp/scene.json", DESIGN_REPLIES="/tmp/replies.json")
    ui = Controls()
    # GTK popovers and drag icons use transparent X windows. The compositor must
    # own the screen before GTK chooses its window visuals.
    compositor = subprocess.Popen(["xcompmgr", "-n"])
    selection = ui.x.XInternAtom(ui.display, b"_NET_WM_CM_S0", 0)
    wait_for(lambda: ui.x.XGetSelectionOwner(ui.display, selection), "private display compositor")
    if case["id"] == "workspaces.drag-tab":
        ui.fix_viewport()
    app = subprocess.Popen(["/opt/jam/bin/Jam", "--restore-session"], cwd=PROJECT)
    def ready():
        if app.poll() is not None:
            raise RuntimeError(f"Desktop exited with status {app.returncode}")
        return Path("/tmp/scene-ready").exists()
    wait_for(ready, "GTK window")
    ui.element("Jam", role="frame")
    ui.focus("Jam")
    time.sleep(.30)
    try:
        operate(ui, case)
        verify_state(ui, case)
        time.sleep(.45)
    except Exception:
        print(ui.tree(), flush=True)
        raise
    if os.getenv("DESIGN_DEBUG_TREE"):
        print(ui.tree(), flush=True)
    view = ImageGrab.grab(xdisplay=os.environ["DISPLAY"])
    if view.size != (width, height):
        raise ValueError(f"Unexpected display dimensions {view.size}")
    if case["id"] == "chips.rename":
        verify_rename(ui)
    view.save("/output/capture.png")
    app.terminate()
    daemon.terminate()
    compositor.terminate()
    xserver.terminate()


if __name__ == "__main__":
    main()
