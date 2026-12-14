"""Own independent native client processes sharing one isolated product profile."""

import subprocess

from .driver import Desktop


class Clients:
    def __init__(self, primary):
        self.primary = primary
        self.members = {"primary": primary}
        self.pids = {"primary": primary.client_pid()}

    def open(self, name):
        assert name not in self.members, f"Client already exists: {name}"
        app = self.primary.app
        if self.primary.platform == "macos":
            # Distinct bundle paths let AppKit distinguish independent processes
            # with the same bundle ID. Both still use the exact same profile.
            app = self.primary.profile.root / ("client-" + name) / "Jam.app"
            app.parent.mkdir()
            subprocess.run(["/bin/cp", "-cR", str(self.primary.app), str(app)],
                           check=True, capture_output=True, timeout=60)
        peer = Desktop(self.primary.platform, self.primary.endpoint, app, self.primary.profile)
        peer.clipboard_owner = self.primary
        self.members[name] = peer
        peer.launch()
        pid = peer.client_pid()
        assert pid not in self.pids.values(), "Second client reused an existing application process"
        self.pids[name] = pid
        self.primary.observations.append({"action": "open_client", "name": name, "pid": pid,
                                          "primary_pid": self.pids["primary"]})
        return self.select(name)

    def select(self, name):
        ui = self.members[name]
        ui.activate()
        assert ui.client_pid() == self.pids[name], "Native client ownership changed"
        return ui

    def close(self, name):
        assert name != "primary", "Keep the primary client for fixture teardown"
        ui = self.members[name]
        if ui.session is not None:
            ui.quit()
        del self.members[name]
        self.pids.pop(name, None)
        return self.select("primary")

    def close_all(self):
        failures = []
        for name in list(self.members):
            if name != "primary":
                try:
                    self.close(name)
                except Exception as error:
                    failures.append(f"{name}: {error}")
        assert not failures, "Secondary client cleanup failed: " + "; ".join(failures)
