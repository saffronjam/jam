import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


@unittest.skipUnless(sys.platform == "linux", "Linux GTK session")
class LinuxSessionTests(unittest.TestCase):
    def test_native_tests_isolate_runtime_before_starting_the_bus(self):
        with tempfile.TemporaryDirectory() as temp:
            parent = Path(temp)
            marker = parent / "doc"
            marker.touch()
            # Inspect the environment at bus startup without launching desktop services.
            probes = {
                "pkg-config": "exit 0",
                "xvfb-run": "exit 0",
                "dbus-run-session": 'stat -c "%n %a %u" "$XDG_RUNTIME_DIR"\nexit "$STATUS"',
            }
            for name, body in probes.items():
                probe = parent / name
                probe.write_text(f"#!/bin/sh\n{body}\n")
                probe.chmod(0o700)
            seen = set()
            for status in (0, 17):
                result = subprocess.run(
                    ["bash", "scripts/build-linux-desktop", "--test"],
                    cwd=Path(__file__).resolve().parents[2],
                    text=True,
                    capture_output=True,
                    env={"PATH": f"{parent}:/usr/bin:/bin", "XDG_RUNTIME_DIR": temp, "STATUS": str(status)},
                )
                self.assertEqual(result.returncode, status, result.stderr)
                runtime, mode, owner = result.stdout.strip().rsplit(" ", 2)
                self.assertNotEqual(runtime, temp)
                self.assertEqual((mode, owner), ("700", str(os.getuid())))
                self.assertNotIn(runtime, seen)
                seen.add(runtime)
                self.assertFalse(Path(runtime).exists())
                self.assertTrue(marker.exists())
