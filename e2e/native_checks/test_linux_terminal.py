"""Installed GTK pane focus, rendering cost, and independent shell lifetime."""
import io
import json
import os
from pathlib import Path
import time

import pytest
from PIL import Image

from jam_e2e.cases import Case
from jam_e2e.driver import wait
from jam_e2e.visual import surface_sampler


@pytest.fixture
def case():
    return Case("LINUX-TERMINAL", "Split shell lifetime", ())


def process_sample(pid):
    # Drop the parenthesized process name first; field 3 is now at index zero.
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return {"cpu_seconds": (int(stat[11]) + int(stat[12])) / os.sysconf("SC_CLK_TCK"),
            "resident_bytes": int(stat[21]) * os.sysconf("SC_PAGE_SIZE")}


def observe_frame(ui, index, color):
    # Time the last PTY write of a burst through to its appearance on the
    # compositor. WebDriver screenshot acquisition is included in this bound.
    path = ui.profile.repo / f"frame-{index}"
    capture, _ = surface_sampler(ui, "Terminal", "terminal", 1)
    ui.type_shell_command(f"python3 pixel_probe.py {index} {' '.join(map(str, color))}")
    ui.key("ENTER")

    def visible():
        if not path.exists():
            return None
        png = capture()
        end = time.monotonic_ns()
        pixels = Image.open(io.BytesIO(png)).convert("RGB")
        if any(n >= 100 and all(abs(a - b) <= 5 for a, b in zip(rgb, color))
               for n, rgb in pixels.getcolors(pixels.width * pixels.height)):
            return (end - int(path.read_text())) / 1_000_000

    return wait(visible, "PTY color burst visible in compositor screenshot")


def test_split_terminals_survive_relaunch(jam, pytestconfig):
    ui = jam.ui
    pid = ui.client_pid()
    ui.chord("ctrl+shift+e")
    jam.count("panes", 2)
    original = jam.pids()
    markers = ["left-shell-witness", "right-shell-witness"]
    owners = []
    before = process_sample(pid)
    started = time.monotonic()
    for index, marker in enumerate(markers):
        ui.click("Terminal", "terminal", index=index)
        jam.run_focused(f"seq 1 1000; echo {marker}")
        matches = [pane["id"] for pane in jam.profile.layout()["panes"]
                   if marker in jam.profile.capture(pane["id"])]
        assert len(matches) == 1
        owners.append(matches[0])
    assert len(set(owners)) == 2, "Input to both physical panes reached the same shell"
    samples = [before, process_sample(pid)]
    (jam.profile.repo / "pixel_probe.py").write_text(
        "import sys, time\nfrom pathlib import Path\n"
        "index, *color = sys.argv[1:]\n"
        "for number in range(800): print(number)\n"
        "start = time.monotonic_ns()\n"
        "print('\\033[48;2;' + ';'.join(color) + 'm' + ' ' * 24 + '\\033[0m', flush=True)\n"
        "p = Path('frame-' + index); tmp = p.with_suffix('.tmp')\n"
        "tmp.write_text(str(start)); tmp.replace(p)\n"
    )
    latencies = []
    for index, (width, height, color) in enumerate([
        (880, 560, (236, 18, 174)), (1020, 680, (28, 108, 232)), (900, 600, (24, 169, 78)),
    ]):
        ui.resize(width, height)
        latencies.append(observe_frame(ui, index, color))
        samples.append(process_sample(pid))
    metrics = {"elapsed_seconds": time.monotonic() - started, "samples": samples,
               "pty_write_to_compositor_capture_upper_bound_ms": latencies,
               "client_cpu_seconds": samples[-1]["cpu_seconds"] - before["cpu_seconds"],
               "max_sampled_resident_bytes": max(s["resident_bytes"] for s in samples)}
    artifacts = Path(pytestconfig.getoption("--artifacts-dir"))
    artifacts.mkdir(parents=True, exist_ok=True)
    (artifacts / "split-process-samples.json").write_text(json.dumps(metrics, indent=2))
    for index, marker in enumerate(markers):
        ui.click("Terminal", "terminal", index=index)
        jam.run_focused(f"echo {marker}")
    ui.quit()
    wait(lambda: pid not in ui.application_pids(), "original GUI process exits")
    assert jam.pids() == original
    ui.launch()
    for index, (owner, marker) in enumerate(zip(owners, markers, strict=True)):
        ui.click("Terminal", "terminal", index=index)
        jam.run_focused(f"echo reattached-{index}")
        wait(lambda: f"reattached-{index}" in jam.profile.capture(owner), "same live PTY after relaunch")
        assert marker in jam.profile.capture(owner)
    assert jam.pids() == original


def test_workspace_metadata_and_pane_card_layout(jam, pytestconfig):
    from selenium.webdriver.common.by import By
    from jam_e2e.driver import literal

    ui = jam.ui
    with (jam.profile.repo / "tracked.txt").open("a") as tracked:
        tracked.write("additional line\n" * 7)
    name = jam.profile.layout()["workspaces"][0]["name"]
    row = f"//list_item[@name={literal(name)}]"

    def row_layout():
        labels = {}
        for text in (name, "main", "+7", "−0"):
            query = f"{row}//label[@name={literal(text)}]"
            label = next((label for label in ui.session.find_elements(By.XPATH, query)
                          if label.is_displayed()), None)
            if label is None:
                return None
            labels[text] = label.rect
        return labels

    # The counts slide into place and the window can move during startup.
    previous = None

    def settled_layout():
        nonlocal previous
        current = row_layout()
        settled = current == previous
        previous = current
        return current if settled else None

    labels = wait(settled_layout, "workspace row with both Git counts in place")

    def center_y(rect):
        return rect["y"] + rect["height"] / 2

    # Without a pull or merge request, the counts center across both lines.
    row_center = (labels[name]["y"] + labels["main"]["y"] + labels["main"]["height"]) / 2
    assert abs(center_y(labels["+7"]) - row_center) <= 3
    assert abs(center_y(labels["−0"]) - center_y(labels["+7"])) <= 1
    assert labels["−0"]["x"] > labels["+7"]["x"] > labels[name]["x"]
    assert labels["main"]["x"] == labels[name]["x"]
    assert center_y(labels["main"]) > center_y(labels[name])

    root = Path(pytestconfig.getoption("--artifacts-dir"))
    before = {name: ui.element(name, "button").rect for name in ("Split right", "Split down", "Close terminal")}
    (root / "pane-controls.json").write_text(json.dumps(before, indent=2))
    ui.session.save_screenshot(str(root / "pane-controls.png"))
    ui.click("Split down", "button")
    jam.count("panes", 2)
    terminals = sorted((ui.element("Terminal", "terminal", index=i).rect for i in range(2)),
                       key=lambda r: r["y"])
    controls = sorted((ui.element("Close terminal", "button", index=i).rect for i in range(2)),
                      key=lambda r: r["y"])
    for terminal, button in zip(terminals, controls):
        assert button["y"] + button["height"] <= terminal["y"]
        assert 0 < terminal["y"] - center_y(button) < 40
    gap = controls[1]["y"] - (terminals[0]["y"] + terminals[0]["height"])
    assert gap >= 5, "The split must leave a visible gutter between pane cards"
    ui.session.save_screenshot(str(root / "workspace-pane-cards.png"))


def test_open_worktree_palette_result_tracks_repository_readiness(jam):
    ui, profile = jam.ui, jam.profile
    metadata = profile.repo / ".git"
    parked = profile.root / "parked-git-metadata"

    def repository_ready(present):
        context = profile.layout()["workspaces"][0].get("context")
        return context and context["ready"] and bool(context["repository"]) == present

    metadata.rename(parked)
    try:
        wait(lambda: repository_ready(False), "workspace inspection sees an ordinary directory")
        ui.chord("ctrl+shift+p")
        ui.fill("Search commands, workspaces, tabs, and panes", "Open Worktree")
        ui.element("Open Worktree", "row", enabled=False)
        ui.key("ENTER")
        ui.element("Open Worktree", "row", enabled=False)
    finally:
        parked.rename(metadata)

    wait(lambda: repository_ready(True), "workspace inspection discovers the Git repository")
    ui.element("Open Worktree", "row", enabled=True)
    ui.key("ENTER")
    ui.element("Filter by branch or path", "field")
