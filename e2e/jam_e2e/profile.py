import json
import os
import re
import shlex
import signal
import shutil
import stat
import subprocess
import sys
import time
import uuid
from pathlib import Path


def fixture_shell():
    # Recent macOS releases omit the launch environment of system-signed bash
    # from ps. The process observer needs to see each fixture pane's socket.
    if sys.platform == "darwin":
        return shutil.which("bash", path="/opt/homebrew/bin:/usr/local/bin") or "/bin/bash"
    return "/bin/bash"


class Profile:
    def __init__(self, root: Path, cli: Path, daemon: Path):
        self.root, self.cli, self.daemon = root, cli, daemon
        self.suspended_daemon = None
        self.home = root / "home"
        self.config = root / "config" / "jam" / "config.toml"
        self.state = root / "state"
        self.repo = self.home / "Project ü with spaces"
        self.socket = root / "run" / "jam.sock"
        self.temporary = root / "tmp"
        for directory in (self.home, self.config.parent, self.state, self.socket.parent, self.repo, self.temporary):
            directory.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.env = dict(
            os.environ,
            HOME=str(self.home),
            TMPDIR=str(self.temporary),
            XDG_CONFIG_HOME=str(root / "config"),
            XDG_STATE_HOME=str(root / "xdg-state"),
            XDG_DATA_HOME=str(root / "data"),
            XDG_RUNTIME_DIR=str(self.socket.parent),
            JAM_STATE_DIR=str(self.state),
            JAM_SOCKET=str(self.socket),
            JAM_DAEMON=str(daemon),
            JAM_DEFAULTS_SUITE="dev.saffronjam.e2e." + uuid.uuid4().hex,
            GIT_CONFIG_GLOBAL=os.devnull,
            GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="E2E",
            GIT_AUTHOR_EMAIL="e2e@example.invalid",
            GIT_COMMITTER_NAME="E2E",
            GIT_COMMITTER_EMAIL="e2e@example.invalid",
            SHELL=fixture_shell(),
            JAM_E2E_CLI=str(cli),
        )
        if sys.platform == "darwin":
            self.env["CFFIXED_USER_HOME"] = str(self.home)
            (self.home / "Library").mkdir(mode=0o700)
        # Never inherit agent credentials into a fixture shell.
        for key in list(self.env):
            if any(token in key for token in ("TOKEN", "API_KEY", "SECRET", "AUTHORIZATION")):
                self.env.pop(key)
        self.env.pop("SSH_AUTH_SOCK", None)
        for key in (
            "CODEX_THREAD_ID",
            "CODEX_SESSION_ID",
            "CLAUDECODE",
            "JAM_PANE_GENERATION",
            "JAM_SKILL_PATH",
            "JAM_AGENT_ID",
            "JAM_AGENT_RUN_ID",
            "JAM_PANE_ID",
            "JAM_WORKSPACE_ID",
            "JAM_REMOTE",
        ):
            self.env.pop(key, None)
        self.env["PATH"] = os.pathsep.join(
            (str(root / "bin"), str(cli.parent), "/usr/bin", "/bin", "/usr/sbin", "/sbin")
        )
        (root / "bin").mkdir()
        if sys.platform == "darwin":
            # macOS path_helper puts system-wide providers ahead of the fixture
            # in Bash login shells, including Jam's headless provider launches.
            (self.home / ".bash_profile").write_text("export PATH=" + shlex.quote(self.env["PATH"]) + "\n")
        self.env.pop("CLAUDE_CONFIG_DIR", None)
        self.env["CODEX_HOME"] = str(self.home / ".codex")
        self.env["CLAUDE_CONFIG_DIR"] = str(self.home / ".claude")
        display = os.environ.get("WAYLAND_DISPLAY")
        runtime = os.environ.get("XDG_RUNTIME_DIR")
        if display and runtime and not os.path.isabs(display):
            # The app keeps private runtime files while reaching the runner's
            # isolated compositor through an absolute Wayland socket path.
            self.env["WAYLAND_DISPLAY"] = str(Path(runtime) / display)
        self.git("init", "-b", "main")
        (self.repo / "tracked.txt").write_text("first\nsecond\n")
        self.git("add", ".")
        self.git("commit", "-m", "Fixture")

    def git(self, *args):
        return subprocess.run(
            ["git", *args],
            cwd=self.repo,
            env=self.env,
            check=True,
            capture_output=True,
            text=True,
            timeout=30,
        ).stdout

    def call(self, *args):
        try:
            result = subprocess.run(
                [str(self.cli), "--json", *args],
                env=self.env,
                capture_output=True,
                text=True,
                timeout=30,
                check=True,
            )
        except subprocess.CalledProcessError as error:
            error.add_note("Public CLI error: " + error.stderr)
            raise
        reply = json.loads(result.stdout)
        rejected = isinstance(reply, dict) and ("Error" in reply or "error" in reply)
        if rejected or tuple(args[:2]) not in {
            ("pane", "capture"),
            ("workspace", "list"),
            ("coordinate", "list"),
        }:
            with (self.root / "cli-events.jsonl").open("a") as log:
                log.write(json.dumps({"argv": args, "reply": reply}) + "\n")
        if rejected:
            raise AssertionError(f"Public CLI rejected {args!r}: {reply}")
        return reply

    def layout(self):
        return self.call("workspace", "list")["State"]

    def capture(self, pane):
        return self.call("pane", "capture", "--pane", pane)["Capture"]

    def write_config(self, text):
        self.config.write_text(text)

    def release_native_home(self):
        if sys.platform != "darwin":
            return
        library = self.home / "Library"
        try:
            metadata = library.lstat()
        except FileNotFoundError:
            return
        assert stat.S_ISDIR(metadata.st_mode) and metadata.st_uid == os.geteuid()
        assert library.resolve().is_relative_to(self.root.resolve())
        # macOS can add a delete-deny ACL to the isolated Library. Remove
        # it only from this fixture directory before TemporaryDirectory exits.
        subprocess.run(["/bin/chmod", "-N", str(library)], check=True,
                       capture_output=True, text=True, timeout=10)

    def stop(self):
        if self.socket.exists():
            pid = None
            receipt = self.socket.parent / "release.json"
            if receipt.is_file():
                pid = json.loads(receipt.read_text())["pid"]
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    # A failed setup may already have reaped its supervised
                    # daemon. Its stale private socket needs no stop request.
                    return
            try:
                self.call("daemon", "stop")
            except Exception as error:
                if pid is not None:
                    try:
                        self._terminate_owned_daemon(pid)
                    except (
                        OSError,
                        subprocess.SubprocessError,
                        AssertionError,
                        ValueError,
                    ) as cleanup:
                        error.add_note(f"Owned daemon termination failed: {cleanup}")
                raise

    def owned_daemon_status(self, pid):
        value = subprocess.run(
            ["/bin/ps", "eww", "-p", str(pid), "-o", "stat=,command="],
            check=False,
            capture_output=True,
            text=True,
            timeout=5,
        )
        if value.returncode == 1 and not value.stdout.strip():
            return None
        value.check_returncode()
        status, command = value.stdout.strip().split(None, 1)
        if status.startswith("Z"):
            return None
        for key, expected in (("JAM_SOCKET", self.socket), ("JAM_STATE_DIR", self.state)):
            assert re.search(
                rf"(?:^|\s){key}=" + re.escape(str(expected)) + r"(?:\s|$)", command
            ), f"Refusing to signal PID {pid}: it does not belong to this private profile"
        return status

    def release_checkout(self):
        if (self.repo / ".git/hooks/post-checkout").exists():
            (self.root / "checkout.release").touch()

    def suspend_daemon(self):
        assert self.suspended_daemon is None
        receipt = json.loads((self.socket.parent / "release.json").read_text())
        pid = receipt["pid"]
        assert self.owned_daemon_status(pid), "The fixture daemon is not running"
        os.kill(pid, signal.SIGSTOP)
        self.suspended_daemon = pid
        return pid

    def resume_daemon(self):
        if self.suspended_daemon is None:
            return
        pid = self.suspended_daemon
        if self.owned_daemon_status(pid):
            os.kill(pid, signal.SIGCONT)
        self.suspended_daemon = None

    def _terminate_owned_daemon(self, pid):
        def owned_and_alive():
            return self.owned_daemon_status(pid) is not None

        for request, budget in ((signal.SIGTERM, 3), (signal.SIGKILL, 2)):
            if not owned_and_alive():
                return
            os.kill(pid, request)
            with (self.root / "cleanup.events").open("a") as log:
                log.write(json.dumps({"pid": pid, "signal": request.name}) + "\n")
            deadline = time.monotonic() + budget
            while owned_and_alive():
                if time.monotonic() >= deadline:
                    break
                time.sleep(0.05)
            else:
                return
        raise AssertionError(f"Owned daemon PID {pid} did not exit after forced cleanup")
