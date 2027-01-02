"""Populate the reference workspace with disposable PTYs and the catalog's service data."""
import json
from pathlib import Path
import shutil
import subprocess
import time

FIXTURES = Path("/fixtures")
HOME_DIR = Path("/home/demo")
PROJECT = HOME_DIR / "Projects/jam"
STATE = HOME_DIR / ".local/state/jam"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def jam(*args):
    reply = json.loads(subprocess.check_output(["/opt/jam/bin/jam", "--json", *args], cwd=PROJECT, text=True))
    if "Error" in reply:
        raise RuntimeError(reply["Error"])
    return reply


def prepare_project(case):
    PROJECT.mkdir(parents=True)
    STATE.mkdir(parents=True, mode=0o700)
    config = HOME_DIR / ".config/jam/config.toml"
    config.parent.mkdir(parents=True)
    gtk = HOME_DIR / ".config/gtk-4.0/settings.ini"
    gtk.parent.mkdir(parents=True)
    gtk.write_text("[Settings]\ngtk-cursor-blink=false\ngtk-enable-animations=false\n")
    settings = f'appearance = "{case["scheme"]}"\nautomatic_check_updates = false\n'
    if "preview-javascript" in case["actions"]:
        settings += "html_preview_javascript = true\n"
    config.write_text(settings)
    (config.parent / "desktop-theme").write_text(case["theme"])
    run("git", "init", "-q", "-b", "main", cwd=PROJECT)
    for name in ("Guide.md", "index.html", "report.pdf", "latency.csv", "signal.png", "sample.mp4", "settings.swift", "deployment.yaml"):
        shutil.copyfile(FIXTURES / name, PROJECT / name)
    (PROJECT / "sample.bin").write_bytes(b"\x00\x01\x02\x03")
    if case["id"] in ("previews.diff", "workspaces.changes"):
        (PROJECT / "settings.swift").write_text("let refreshSeconds = 10\n")
    run("git", "add", ".", cwd=PROJECT)
    run("git", "-c", "user.name=Demo", "-c", "user.email=demo@example.invalid", "commit", "-qm", "Initial", cwd=PROJECT)
    shutil.copyfile(FIXTURES / "settings.swift", PROJECT / "settings.swift")
    if case["id"] == "workspaces.changes":
        (PROJECT / "src").mkdir(exist_ok=True)
        for file in ("editor.swift", "window.swift"):
            (PROJECT / "src" / file).write_text("import Foundation\n")


def split(a, b, vertical=False, ratio=0.54):
    return {"Split": {"vertical": vertical, "ratio": 0.5 if vertical else ratio, "a": a, "b": b}}


def workspace(identity, name, path, **fields):
    return dict(id=identity, name=name, path=str(path), tabs=[], auto_name=False, **fields)


def prepare_scene(case):
    actions = dict((action.split(" ", 1) + [""])[:2] for action in case["actions"])
    native = case["id"].startswith("terminals.")
    first_state = jam("workspace", "create", str(PROJECT), "--name", "jam")["State"]
    root = first_state["workspaces"][0]
    ws = root["id"]
    first = root["tabs"][0]["root"]["Leaf"]
    panes = [first]
    for _ in range(3 if actions.get("layout") == "mixed" else 2):
        layout = jam("pane", "split", "--pane", panes[-1], "--direction", "right")["State"]
        panes.append(next(p["id"] for p in layout["panes"] if p["id"] not in panes))
    for pane, name in zip(panes, ("shell", "build", "tests")):
        jam("pane", "send", "--pane", pane, "--text", "native" if native else name, "--enter")
    for pane, marker in zip(panes, ("git status", "cargo build", "cargo test")):
        until = time.monotonic() + 5
        while ("Ready." if native else marker) not in jam("pane", "capture", "--pane", pane)["Capture"]:
            if time.monotonic() > until:
                raise RuntimeError("Terminal fixture did not produce its ready text")
            time.sleep(.04)
    records = {p["id"]: p for p in layout["panes"]}
    primary, secondary, third = (records[k] for k in panes[:3])
    for record, title in zip((primary, secondary, third), ("Shell" if native else "zsh", "Shell" if native else "Build", "Tests")):
        record.update(title=title, cwd=str(HOME_DIR / "Projects/Atlas" if native else PROJECT), status="idle")
    coord = panes[-1]
    leaf, right, bottom = ({"Leaf": k} for k in panes[:3])
    layout_mode = actions.get("layout")
    tree = split(leaf, right)
    if layout_mode == "single" or "stopped" in actions:
        tree = leaf
    elif layout_mode in ("stack", "stacked"):
        tree = split(leaf, right, True)
    elif layout_mode == "mixed":
        tree = split(leaf, split(right, bottom, True), ratio=0.55)
    root.update(name="Atlas" if native else "jam", auto_name=False, active_pane=first,
                branch="main", repository=str(PROJECT / ".git"), main_path=str(PROJECT))
    if "find" in actions:
        root["active_pane"] = panes[1]
    root["tabs"] = [dict(id="main", name="Terminal" if native else "Development", root=tree)]
    for i in range(1, int(actions.get("tabs", 0)) + 1):
        root["tabs"].append(dict(id=f"tab-{i}", name=f"Terminal {i}", root=leaf))
    if not native and "coordinator-available" not in actions:
        root["coordinator"] = dict(pane=coord, provider="claude", id="studio")
        records[coord].update(agent_provider="claude", agent_role="coordinator", title="Coordinator", cwd=str(PROJECT))
    if "agents" in actions:
        primary.update(agent_provider="codex", agent_role="worker", status=actions["agents"])
        secondary.update(agent_provider="claude", agent_role="reviewer", status="working")
    if "progress" in actions:
        primary["progress"] = [dict(label=k, percent=v) for k, v in (("Inspect", 100), ("Implement", 65), ("Verify", 0))]
    if "stopped" in actions:
        mode = actions["stopped"]
        primary.update(exited=True, status="stopped")
        if mode != "shell":
            primary.update(agent_role="worker", agent_provider="codex",
                           agent_resume=dict(id="review", verified_launch=mode == "managed", session="fixture-session"))
    if "links" in actions:
        primary["links"] = [jam("pane", "link", "--pane", first, "add", "--name", f"Report {i}" if i else "Preview",
                                "--url", f"https://example.invalid/preview/{i}")["PaneLink"]
                            for i in range(int(actions["links"]))]
        for link in primary["links"]:
            link["close"] = "agent"
    if "tint" in actions:
        root["tint"] = actions["tint"]
    child = workspace("worktree", "terminal-search", HOME_DIR / "Worktrees/jam/terminal-search",
                      parent=ws, branch="feature/terminal-search", linked_checkout=True, repository=root["repository"])
    local = dict(revision=1, workspaces=[root], panes=list(records.values()))
    selected = ws
    remote = None
    if not native and layout_mode != "empty":
        if actions.get("confirm") != "project":
            local["workspaces"].append(child)
        local["workspaces"].append(workspace("notes", "Playground", HOME_DIR / "Projects/Playground"))
        machine = dict(id="build", name="Build server", destination="demo@build.example.invalid",
                       os=dict(platform="linux", distro="ubuntu", system="Linux", arch="x86_64"))
        (STATE / "remotes.json").write_text(json.dumps([machine]))
        if actions.get("remote") not in ("connecting", "offline"):
            remote = dict(revision=1, panes=[], workspaces=[workspace("build|docs", "documentation", "/srv/documentation")])
    if layout_mode == "empty":
        local = dict(revision=1, panes=[], workspaces=[])
        selected = ""
    if layout_mode == "no-terminals":
        selected = "notes"
    services = json.loads((FIXTURES / "services.json").read_text())
    for kind in ("agents", "tasks"):
        for record in services["request.Coordination"]["Coordination"][kind]:
            record["root"] = ws
    for checkout in services["request.Worktrees"]["Worktrees"]["checkouts"]:
        checkout["path"] = checkout["path"].replace("~/", str(HOME_DIR) + "/")
    for integration in services["agent_integrations"]:
        integration["changed"] = False
    replies = {k.removeprefix("request."): v for k, v in services.items() if k.startswith("request.")}
    replies["Capabilities"]["Capabilities"] += ["file_preview", "file_preview_git", "worktree_branches", "worktree_branch_modes"]
    replies["Worktrees"]["Worktrees"].update(common_dir=str(PROJECT / ".git"), main_path=str(PROJECT))
    replies["WorktreeBranches"] = {"WorktreeBranches": [dict(name="main", reference="main", remote=False, checkout=str(PROJECT))]}
    replies["GitSummary"] = {"GitSummary": dict(added=0, removed=0)}
    if "git" in actions:
        replies["GitSummary"] = {"GitSummary": dict(added=142, removed=28, review=dict(
            provider="github", number=42, url="https://example.invalid/pull/42", title="Terminal navigation", draft=True))}
    usage = actions.get("usage")
    report = dict(provider="codex" if usage == "codex" else "claude", profile_key="studio", account_key="studio",
                  account_label="studio@example.invalid" if usage else "Demo account", active_sessions=2,
                  checking=False, error="Login required" if usage == "keychain" else None,
                  windows=[dict(key=k, label=label, percent=v, resets_at=date if usage else None)
                           for k, label, v, date in (("five_hour", "5h", 64 if usage else 31, 1893456000),
                                                      ("weekly", "7d", 32 if usage else 18, 1893715200))])
    if usage:
        report["extra"] = dict(label="Extra usage", unit="EUR", used=12, limit=50)
    Path("/tmp/scene.json").write_text(json.dumps(dict(case, layout=local, remote_layout=remote, first=first,
                                                       coord=coord, selected=selected, report=report, services=services, replies=replies)))
    Path("/tmp/replies.json").write_text(json.dumps(replies))
