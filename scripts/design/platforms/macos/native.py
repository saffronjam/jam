"""A real VT surface in the shipped app backed by a disposable local PTY."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import signal
import subprocess
import time


@contextmanager
def terminal_snapshot(app, cli, home, env, actions):
    state_dir = Path(env["JAM_STATE_DIR"])
    socket = Path(env["JAM_SOCKET"])
    assert state_dir.parent == home and socket.parent == home and not socket.exists()
    find = next((a.partition(" ")[2] for a in actions if a.split()[0] == "find"), None)
    repo = home / ("Atlas" if find is None else "jam")
    repo.mkdir()
    subprocess.run(["git", "init", "-q", "-b", "main", str(repo)], env=env, check=True)
    shell = home / "design-shell"
    shell.write_text("""#!/bin/sh
printf '\\033[?25l\\033[2J\\033[H'
printf 'Atlas / terminal reference\\n\\n'
printf '  default   \\033[1mbold\\033[0m   \\033[4munderlined\\033[0m\\n\\n'
printf '  Colors    \\033[31mred\\033[0m  \\033[32mgreen\\033[0m  \\033[34mblue\\033[0m\\n'
printf '  Coverage  \\033[38;2;234;164;93m████████░░░░\\033[0m  67%%\\n'
printf '  Unicode   ┌───┐   ░▒▓█   →\\n'
printf '            └───┘\\n\\n'
printf '  Ready.\\n'
exec /bin/cat >/dev/null
""")
    if find is not None:
        # Use the same two independent PTY transcripts as the Linux driver.
        shell.write_bytes((Path(__file__).resolve().parents[1] / "linux/terminal.sh").read_bytes())
        env["JAM_DESIGN_FIND_QUERY"] = find
    shell.chmod(0o700)
    env.update(SHELL=str(shell), JAM_DAEMON=str(app / "Contents/MacOS/jamd"), XDG_RUNTIME_DIR=str(home),
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", ZDOTDIR=str(home))
    def jam(*args):
        reply = subprocess.run([cli, "--json", *args], env=env, cwd=repo, capture_output=True,
                               text=True, timeout=10, check=True)
        obj = json.loads(reply.stdout)
        if "Error" in obj or "error" in obj:
            raise ValueError(f"Local fixture request failed: {obj}")
        return obj

    daemon = subprocess.Popen([env["JAM_DAEMON"]], env=env, cwd=home, start_new_session=True,
                              stdout=subprocess.DEVNULL, stderr=None)
    try:
        until = time.monotonic() + 10
        while not socket.exists():
            if time.monotonic() > until or daemon.poll() is not None:
                raise ValueError("Private Jam daemon failed to start")
            time.sleep(.05)
        state = jam("workspace", "create", str(repo), "--name", repo.name)["State"]
        root = state["workspaces"][0]
        if actions == ["layout stacked"] or find is not None:
            pane = root["tabs"][0]["root"]["Leaf"]
            state = jam("pane", "split", "--pane", pane, "--direction", "down" if find is None else "right")["State"]
        elif actions != ["layout single"]:
            raise ValueError(f"Unknown native scene {actions}")
        if find is not None:
            split = state["workspaces"][0]["tabs"][0]["root"]["Split"]
            split["ratio"] = 0.54
            left = split["a"]["Leaf"]
            state["workspaces"][0]["active_pane"] = split["b"]["Leaf"]
            for pane in state["panes"]:
                jam("pane", "send", "--pane", pane["id"], "--text", "shell" if pane["id"] == left else "build", "--enter")
        for pane in state["panes"]:
            marker = "Ready." if find is None else ("git status" if pane["id"] == left else "cargo build")
            until = time.monotonic() + 10
            while marker not in jam("pane", "capture", "--pane", pane["id"]).get("Capture", ""):
                if time.monotonic() > until:
                    raise ValueError("Fixture terminal never displayed its ready line")
                time.sleep(.05)
            pane.update(title="Shell" if find is None else ("zsh" if pane["id"] == left else "Build"), cwd=f"~/Projects/{repo.name}")
        state["workspaces"][0]["tabs"][0]["name"] = "Terminal" if find is None else "Development"
        snapshot = state_dir / "scene.json"
        snapshot.write_text(json.dumps({"State": state, "selected_workspace": root["id"]}))
        yield ["--capture-state", str(snapshot)]
    finally:
        try:
            if daemon.poll() is None and socket.exists():
                jam("daemon", "stop")
                try:
                    daemon.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if daemon.poll() is None:
                daemon.terminate()
                try:
                    daemon.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    os.killpg(daemon.pid, signal.SIGKILL)
                    daemon.wait()
