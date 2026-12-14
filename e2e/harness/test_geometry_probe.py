"""The size observer records real kernel PTY changes and SIGWINCH delivery."""

import fcntl
import json
import os
import pty
import subprocess
import sys
import termios
from pathlib import Path
from types import SimpleNamespace

import pytest

from jam_e2e import steps
from jam_e2e.driver import wait


def test_geometry_probe_observes_the_actual_pty_resize(tmp_path):
    master, slave = pty.openpty()
    termios.tcsetwinsize(slave, (24, 80))
    output = tmp_path / "geometry.json"

    def controlling_terminal():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
        os.tcsetpgrp(slave, os.getpgrp())

    child = subprocess.Popen(
        [sys.executable, str(Path(__file__).parents[1] / "jam_e2e/geometry_probe.py"), str(output)],
        stdin=slave, stdout=slave, stderr=slave, preexec_fn=controlling_terminal,
    )
    # The child owns the slave. Keeping another slave descriptor in the parent
    # can prevent Darwin's controlling-terminal teardown from completing.
    os.close(slave)
    try:
        wait(output.with_suffix(".ready").exists, "geometry observer startup")
        assert json.loads(output.read_text()) == [{"rows": 24, "columns": 80}]
        termios.tcsetwinsize(master, (36, 120))
        wait(lambda: json.loads(output.read_text())[-1] == {"rows": 36, "columns": 120},
             "kernel SIGWINCH observation")
        assert len(json.loads(output.read_text())) >= 2
        os.write(master, b"exit\n")
        wait(lambda: child.poll() is not None, "geometry observer exit", timeout=5)
        assert child.returncode == 0
        assert output.with_suffix(".stopped").is_file()
    finally:
        if child.poll() is None:
            child.kill()
            wait(lambda: child.poll() is not None, "geometry observer cleanup", timeout=5)
        os.close(master)


@pytest.fixture
def resize_sequence(tmp_path, monkeypatch):
    # The second window initially reports its launch size. GTK delivers
    # SIGWINCH for the requested size after the native window has resized.
    primary = {"rows": 29, "columns": 93}
    launch = {"rows": 27, "columns": 88}
    resized = {"rows": 25, "columns": 80}
    output = tmp_path / "geometry.json"
    output.write_text(json.dumps([primary, launch]))
    memory = {"geometry_sizes": {"primary": primary}}
    jam = SimpleNamespace(ui=None, profile=SimpleNamespace(repo=tmp_path))
    clock = SimpleNamespace(now=0, pending=[resized])

    def advance(seconds):
        clock.now += seconds
        if clock.pending:
            output.write_text(json.dumps(json.loads(output.read_text()) + clock.pending))
            clock.pending.clear()

    monkeypatch.setattr(steps, "time", SimpleNamespace(monotonic=lambda: clock.now, sleep=advance))
    return jam, memory, clock


def test_new_client_records_the_resized_pty_after_the_initial_handoff(resize_sequence):
    jam, memory, _ = resize_sequence
    steps.execute(jam, ("geometry_differs", "primary"), memory)
    steps.execute(jam, ("geometry_record", "second"), memory)
    assert memory["geometry_sizes"]["second"] == {"rows": 25, "columns": 80}


def test_inactive_client_cannot_reclaim_the_pty_during_resize(resize_sequence):
    jam, memory, clock = resize_sequence
    clock.pending.extend([memory["geometry_sizes"]["primary"], clock.pending[0]])
    with pytest.raises(AssertionError, match="Inactive client"):
        steps.execute(jam, ("geometry_differs", "primary"), memory)


def test_recorded_pty_must_remain_stable_even_at_another_non_primary_size(resize_sequence):
    jam, memory, _ = resize_sequence
    with pytest.raises(AssertionError, match="Inactive client"):
        steps.execute(jam, ("geometry_record", "second"), memory)
