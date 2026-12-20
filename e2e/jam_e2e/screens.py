import json
import tomllib
import uuid
import xml.etree.ElementTree as ET

from .driver import wait
from .processes import pane_processes


def _has_result(text, marker):
    # Captures split soft-wrapped rows. The quoted input still cannot match.
    return marker in text.replace("\n", "")


def _mac_cell_labels(cell, top, bottom):
    # A partially visible row can still have a clipped status line.
    for node in cell.iter("AXStaticText"):
        height = float(node.get("height", 0))
        middle = float(node.get("y", 0)) + height / 2
        if height > 0 and float(node.get("width", 0)) > 0 and top <= middle < bottom:
            yield node.get("value") or node.get("label", "")


class Jam:
    def __init__(self, ui, profile):
        self.ui, self.profile = ui, profile
        self.clients = None

    def close_clients(self):
        if self.clients is not None:
            self.clients.close_all()

    def command(self, title):
        self.ui.chord("ctrl+shift+p")
        self.ui.fill("Search commands, workspaces, tabs, and panes", title)

        # Repository inspection and server capability discovery can finish
        # while the filtered result is visible. Submit once the row is enabled.
        def selected_result_ready():
            tree = ET.fromstring(self.ui.tree())
            if self.ui.platform == "macos":
                rows = tree.findall(".//AXSheet//AXScrollArea//AXButton")
                if not rows:
                    return False
                first = rows[0]
                return (first.get("label", "").split(", ")[0] == title
                        and first.get("enabled") == "1")
            rows = tree.findall(".//dialog[@name='Command Palette']//list_item")
            return any(row.get("name") == title
                       and {"selected", "sensitive"} <= set(row.get("states", "").split(", "))
                       for row in rows)

        wait(selected_result_ready, f"selected and enabled palette command {title!r}")
        self.ui.key("ENTER")

    def terminal(self):
        self.ui.click("Terminal", "terminal", index=0)

    def focus_initial_shell(self):
        # The app can show its first window while its private daemon is starting.
        wait(self.profile.socket.is_socket, "initial daemon socket (see the captured jamd.log)")

        def shell_is_ready():
            state = self.profile.layout()
            panes = state["panes"]
            return (len(state["workspaces"]) == 1 and len(panes) == 1
                    and not panes[0]["exited"] and self.profile.capture(panes[0]["id"]).strip())

        # A fresh interactive shell produces output before the test needs to type anything.
        wait(shell_is_ready, "initial workspace and live terminal output")
        if self.ui.platform == "macos":
            # The first window can lose activation while its shell starts.
            # Establish the test client once before the first physical click.
            self.ui.activate_owned_client()
        self.terminal()

    def open_workspace(self):
        self.ui.chord("cmd+o" if self.ui.platform == "macos" else "ctrl+o")

    def remote_shell(self, command=""):
        from .remote import peer_call

        # Initial SSH inspection, socket discovery and forwarding can outlast
        # an ordinary element lookup on the real TCG guest. Observe startup
        # before sending input; the command and its exact result run once.
        self.ui.expect("Remote project", timeout=90)
        self.ui.click("Remote project", "row")
        wait(lambda: self.ui.element("Terminal", "terminal", index=0).is_enabled(),
             "remote terminal accepts input", timeout=90)
        self.terminal()
        marker = "REMOTE_UI_" + uuid.uuid4().hex
        self.ui.type_shell_command((command + "; " if command else "") + "echo; echo "
                                   + marker[:12] + "'" + marker[12:] + "'")
        self.ui.key("ENTER")

        def executed():
            state = peer_call(self.profile, "workspace", "list")["State"]
            captures = {pane["id"]: peer_call(
                self.profile, "pane", "capture", "--pane", pane["id"],
            )["Capture"] for pane in state["panes"]}
            with (self.profile.root / "fixture-remote-input.log").open("a") as log:
                log.write(json.dumps({"marker": marker, "captures": captures}) + "\n")
            return any(_has_result(text, marker) for text in captures.values())

        # TCG guests can take more than 20s to drain a long sequence of real
        # key events. Observe independently without rebuilding CLI SSH tunnels.
        wait(executed, "command physically entered through the remote UI terminal", timeout=60)

    def run(self, command):
        self.terminal()
        self.run_focused(command)

    def run_focused(self, command):
        # New panes have fresh shell settings. Disable echo in a separate turn
        # so the command under assertion cannot appear merely as typed input.
        self._shell("stty -echo; PS1='$ '; PS2='> '; PROMPT_COMMAND=''")
        self._shell(command)

    def _shell(self, command):
        marker = "JAM_RESULT_" + uuid.uuid4().hex
        # The contiguous result marker does not occur in the typed command.
        self.ui.type_shell_command(
            command
            + "; echo; echo "
            + marker[:12]
            + "'" + marker[12:] + "'"
        )
        self.ui.key("ENTER")
        wait(
            lambda: any(
                _has_result(self.profile.capture(p["id"]), marker)
                for p in self.profile.layout()["panes"]
            ),
            "shell command completion",
        )

    def settings(self, category="General"):
        # Settings must remain reachable while testing palette reassignment
        # and unbinding, through each desktop's ordinary settings entry.
        self.ui.open_settings()
        self.ui.click(category, "button")

    def expect_task_status(self, objective, status):
        # The assignment message quotes the objective and the review can have
        # the same status. Require both exact labels in one task row.
        def linux_task():
            tree = ET.fromstring(self.ui.tree())
            for row in tree.iter("list_item"):
                labels = {n.get("name") for n in row.iter("label")
                          if "showing" in n.get("states", "").lower()}
                if {objective, status} <= labels:
                    return True

        scrolled = False

        def mac_task():
            nonlocal scrolled
            tree, _ = self.ui.session.read(visible_rows=True)
            for area in tree.findall(".//AXSheet//AXScrollArea"):
                x, y, width, height = (float(area.get(k, 0)) for k in ("x", "y", "width", "height"))
                if width <= 0 or height <= 0:
                    continue
                rows = [set(_mac_cell_labels(cell, y, y + height)) for cell in area.iter("AXCell")]
                if any({objective, status} <= labels for labels in rows):
                    return True
                # The archive refresh inserts Messages above Tasks. Scroll once
                # after it arrives, then only observe fresh rows as the list settles.
                if not scrolled and any(text == "Messages" or objective in text
                                        for labels in rows for text in labels):
                    scrolled = True
                    self.ui.session.scroll(x + width / 2, y + height / 2, -height)

        wait(mac_task if self.ui.platform == "macos" else linux_task,
             f"task {objective!r} with status {status!r}")

    def save(self):
        self.ui.click("Save", "button")

    def config(self):
        return tomllib.loads(self.profile.config.read_text())

    def expect_config(self, key, value):
        def matches():
            if not self.profile.config.exists():
                return False
            current = self.config()
            for part in key.split("."):
                current = current[part]
            return current == value

        wait(matches, f"persisted {key}={value!r}")

    def count(self, kind, expected):
        def matches():
            state = self.profile.layout()
            objects = (
                state[kind]
                if kind != "tabs"
                else [t for w in state["workspaces"] for t in w["tabs"]]
            )
            return len(objects) == expected

        wait(matches, f"{expected} {kind}")

    def pids(self):
        return pane_processes(self.profile)
