from datetime import datetime, timedelta, timezone
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ci_timing import durations


def job(name, start, duration):
    epoch = datetime(2026, 1, 1, tzinfo=timezone.utc)
    return dict(name=name, status="completed", conclusion="success",
                started_at=(epoch + timedelta(seconds=start)).isoformat(),
                completed_at=(epoch + timedelta(seconds=start + duration)).isoformat())


class TimingTests(unittest.TestCase):
    def test_execution_excludes_queueing_even_when_another_runner_is_busy(self):
        report = durations([
            job("mobile", 0, 100), job("desktop / trust", 0, 5),
            job("desktop / servers (arm)", 7, 40), job("desktop / servers (x86)", 12, 50),
            job("desktop / compile-linux", 15, 20), job("desktop / wayland", 0, 110),
            job("desktop / linux-tests / desktop (0)", 125, 40),
            job("desktop / linux-tests / desktop (1)", 130, 45),
            job("desktop / compile-macos", 100, 25),
            job("desktop / package-linux", 110, 12),
            job("desktop / package-macos", 130, 9),
            job("desktop / macos-tests / desktop (0)", 1000, 50),
            job("desktop / reconcile", 1051, 4),
            dict(name="validation", status="in_progress"),
        ])
        self.assertEqual(report["seconds"], 159)
        self.assertEqual(report["path"], ["wayland", "linux-tests", "reconcile"])
        self.assertEqual(report["wall"], 1055)
        self.assertEqual(report["total"], 510)

    def test_cancelled_before_runner_assignment_does_not_count_as_execution(self):
        report = durations([
            job("desktop / trust", 0, 10),
            dict(job("desktop / compile-macos", 15, 901), conclusion="cancelled",
                 runner_id=0, runner_name="", steps=[]),
            dict(job("desktop / compile-linux", 15, 80), conclusion="cancelled",
                 runner_id=123, runner_name="runner", steps=[{"name": "Compile"}]),
        ])
        self.assertEqual(report["seconds"], 90)
        self.assertEqual(report["total"], 90)
        self.assertEqual(report["path"], ["trust", "compile-linux"])

    def test_past_measurements_charge_setup_before_nested_package(self):
        report = durations([
            job("desktop / wayland", 0, 110),
            job("desktop / linux-tests / package", 110, 12),
            job("desktop / linux-tests / desktop (1)", 130, 45),
            job("desktop / reconcile", 1051, 4),
            job("validation", 1060, 8),
        ])
        self.assertEqual(report["seconds"], 171)
        self.assertEqual(report["path"], ["wayland", "package-linux", "linux-tests", "reconcile"])
        self.assertEqual(report["wall"], 1055)

    def test_slow_server_blocks_both_packages_but_independent_builds_overlap(self):
        report = durations([
            job("desktop / trust", 0, 3), job("desktop / servers (arm)", 5, 65),
            job("desktop / compile-macos", 20, 45),
            job("desktop / package-macos", 100, 10),
            job("desktop / macos-tests / desktop (2)", 350, 16),
            job("desktop / reconcile", 390, 2),
        ])
        self.assertEqual(report["seconds"], 96)
        self.assertEqual(report["path"], ["trust", "servers", "package-macos", "macos-tests", "reconcile"])

    def test_linux_batches_wait_for_the_shared_ssh_peer(self):
        report = durations([
            job("desktop / ssh-peer", 5, 120), job("desktop / wayland", 0, 100),
            job("desktop / package-linux", 15, 55),
            job("desktop / linux-tests / desktop (1)", 180, 40),
            job("desktop / reconcile", 250, 8),
        ])
        self.assertEqual(report["seconds"], 168)
        self.assertEqual(report["path"], ["ssh-peer", "linux-tests", "reconcile"])

    def test_desktop_build_overlaps_the_clean_guest_boot(self):
        report = durations([
            job("desktop / guest", 0, 120), job("desktop / compile-macos", 5, 65),
            job("desktop / package-macos", 210, 10),
            job("desktop / macos-tests / desktop (2)", 350, 16),
            job("desktop / reconcile", 390, 2),
        ])
        self.assertEqual(report["seconds"], 138)
        self.assertEqual(report["path"], ["guest", "macos-tests", "reconcile"])

    def test_empty_or_invalid_evidence_does_not_report_zero(self):
        for jobs in [[], [job("mobile", 0, -3)]]:
            with self.assertRaises(ValueError):
                durations(jobs)
