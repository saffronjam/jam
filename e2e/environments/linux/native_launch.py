"""Keep command launches waitable until the KDE driver has observed their outcome."""

import json
import os
import signal
import stat
from pathlib import Path
from threading import Lock

from gi.repository import GLib


def cgroup_snapshot():
    values = {}
    for name in ("cpu.max", "memory.max", "memory.current", "memory.peak", "memory.events",
                 "pids.max", "pids.current", "pids.events"):
        try:
            values[name] = (Path("/sys/fs/cgroup") / name).read_text().strip()
        except OSError:
            pass
    return values


def stderr_since(start):
    if start is None:
        return ""
    # run.rb redirects driver and child stderr to one file. Reading a fresh
    # descriptor leaves the writer's offset alone, including for a live child.
    try:
        with open("/proc/self/fd/2", "rb") as log:
            end = log.seek(0, os.SEEK_END)
            offset = min(end, max(start, end - 8192))
            log.seek(offset)
            return log.read(end - offset).decode(errors="replace").strip()
    except OSError as error:
        return f"Could not read the WebDriver log: {error}"


class NativeLaunch:
    def __init__(self, appinfo, context, session_id):
        self.pid = None
        self.status = None
        self.lock = Lock()
        self.session_id = session_id
        self.before = cgroup_snapshot()
        stderr = os.fstat(2)
        self.log_start = stderr.st_size if stat.S_ISREG(stderr.st_mode) else None

        def launched(_info, pid, _data):
            self.pid = pid

        appinfo.launch_uris_as_manager(
            [], context, GLib.SpawnFlags.SEARCH_PATH | GLib.SpawnFlags.DO_NOT_REAP_CHILD,
            None, None, launched, None,
        )
        if self.pid is None:
            raise RuntimeError("GIO did not report the PID of the native command")

    def _poll(self):
        if self.status is None:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.status = os.waitstatus_to_exitcode(status)
        return self.status

    def check_running(self, *, timed_out=False):
        with self.lock:
            status = self._poll()
        if status is None and not timed_out:
            return

        if status is None:
            outcome = "still running at the registration deadline"
        elif status < 0:
            try:
                outcome = f"signal {signal.Signals(-status).name} ({-status})"
            except ValueError:
                outcome = f"signal {-status}"
        else:
            outcome = f"exit code {status}"

        output = stderr_since(self.log_start)
        receipt = Path(os.environ["APPIUM_ARTIFACT_OUTPUT_PATH"]) / f"native-launch-{self.pid}-{self.session_id}.json"
        details = {
            "pid": self.pid, "outcome": outcome, "cgroup_before": self.before,
            "cgroup_after": cgroup_snapshot(), "webdriver_stderr": output,
        }
        if status is None:
            try:
                details["process_status"] = (Path("/proc") / str(self.pid) / "status").read_text()
            except OSError:
                pass
        try:
            receipt.write_text(json.dumps(details, indent=2))
            location = f"See {receipt.name}."
        except OSError as error:
            location = f"Could not save {receipt.name}: {error}."
        raise RuntimeError(
            f"Native PID {self.pid} failed AT-SPI registration ({outcome}). "
            f"{location}\nWebDriver stderr since launch:\n{output}"
        )

    def close(self):
        with self.lock:
            if self._poll() is None:
                # The child has not been reaped. Its PID cannot belong to another process.
                os.kill(self.pid, signal.SIGKILL)
                _, status = os.waitpid(self.pid, 0)
                self.status = os.waitstatus_to_exitcode(status)
