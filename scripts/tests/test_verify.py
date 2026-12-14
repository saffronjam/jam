"""Focused verification selects each requested behavior once."""
import contextlib
import io
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verify


class VerifyTests(unittest.TestCase):
    def invoke(self, *ids, platform="linux", env=None):
        with patch.object(sys, "argv", ["verify", *ids]), patch.object(sys, "platform", platform), \
                patch.dict(os.environ, env or {}, clear=True), patch.object(verify, "run") as run:
            verify.main()
            return run.call_args_list

    def test_selects_each_suite_only_once(self):
        calls = self.invoke("TERM-005", "BIND-009", "COORD-001", "LAYOUT-003", "TERM-008")
        self.assertEqual(calls, [
            call("cargo", "test", "--locked", "-p", "jam", "--test", "persistence", "--", "--exact",
                 "term_005_large_output_reaches_its_last_line", "term_008_alternate_screen_restores_history"),
            call("just", "test", "native"),
            call("bash", "scripts/linux-ui-test", "LAYOUT-003"),
        ])

    def test_git_labels_also_verify_the_live_daemon_response(self):
        self.assertEqual(self.invoke("GIT-001", "GIT-003"), [
            call("cargo", "test", "--locked", "-p", "jam", "--test", "persistence", "--", "--exact",
                 "git_summary_matches_native_workspace_rows"),
            call("just", "test", "native"),
        ])

    def test_signed_fixture_build_is_only_requested_when_needed(self):
        self.assertEqual(self.invoke("REMOTE-014", "UPDATE-007"), [
            call("bash", "scripts/linux-ui-test", "--with-release-fixtures", "REMOTE-014", "UPDATE-007"),
        ])
        self.assertEqual(self.invoke("REMOTE-014", env={"JAM_UI_REMOTE_ARCHIVE": "archive"}), [
            call("bash", "scripts/linux-ui-test", "REMOTE-014"),
        ])

    def test_macos_targets_exact_pytest_ids(self):
        calls = self.invoke("LAYOUT-003", "RECOVERY-008", platform="darwin",
                            env={"JAM_UI_INSTALLATION": "app", "JAM_UI_FIXTURE_BUNDLE": "bundle"})
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0].args[-7:], (
            "e2e/tests/test_acceptance.py::test_user_journey[LAYOUT-003]",
            "e2e/tests/test_acceptance.py::test_user_journey[RECOVERY-008]",
            "--app", "app", "--fixture-bundle", "bundle", "--allow-subset",
        ))

    def test_invalid_selection_fails_before_building(self):
        for ids in [("TYPO-001",), ("TERM-003", "TERM-003")]:
            with self.subTest(ids=ids), contextlib.redirect_stderr(io.StringIO()), \
                    self.assertRaises(SystemExit) as failure:
                self.invoke(*ids)
            self.assertEqual(failure.exception.code, 2)
