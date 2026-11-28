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
