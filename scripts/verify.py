#!/usr/bin/env python3
"""Run the same behavioral checks locally and in CI, optionally by ID."""
import argparse
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "e2e"))
from jam_e2e.cases import CASES
from jam_e2e.coverage import inventory, persistence_tests


def run(*args, **kwargs):
    subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def desktop(cases):
    chosen = [case for case in CASES if not cases or case.id in cases]
    if sys.platform == 'linux':
        # The signed installation must match the server and update packages.
        if any(case.fixture for case in chosen):
            from fixtures.build_bundle import recipes
            local = recipes()["recipes"]
            if any(c.fixture and (c.fixture not in local or c.fixture.startswith("update-"))
                   for c in chosen):
                custom = os.environ.get("JAM_UI_REMOTE_ARCHIVE") or os.environ.get("JAM_UI_RELEASES")
                options = [] if custom else ["--with-release-fixtures"]
                run("bash", "scripts/linux-ui-test", *options, *(cases or ["--all"]))
                return
            os.environ["JAM_UI_FIXTURES"] = "1"
        run("bash", "scripts/linux-ui-test", *cases)
    elif sys.platform == 'darwin':
        app = os.environ.get("JAM_UI_INSTALLATION")
        if not app:
            run("just", "build")
            app = "build/Jam.app"
        options = ["--app", app]
        if bundle := os.environ.get("JAM_UI_FIXTURE_BUNDLE"):
            options += ["--fixture-bundle", bundle]
        elif any(c.fixture for c in chosen):
            raise SystemExit("Selected cases require JAM_UI_FIXTURE_BUNDLE and a matching JAM_UI_INSTALLATION")
        paths = ["e2e/tests"]
        if cases:
            paths = [f"e2e/tests/test_acceptance.py::test_user_journey[{case}]" for case in cases]
            options.append("--allow-subset")
        run("uv", "run", "--project", "e2e", "--locked", "pytest", "-c", "e2e/pyproject.toml",
            *paths, *options)
    else:
        raise SystemExit("Desktop checks require macOS or Linux")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('cases', nargs='*', metavar='ID')
    args = parser.parse_args()
    _, owners = inventory()
    if unknown := set(args.cases) - owners.keys():
        parser.error(f"Unknown test IDs: {', '.join(sorted(unknown))}")
    if len(args.cases) != len(set(args.cases)):
        parser.error("Duplicate test IDs")
    if not args.cases:
        run("just", "check")
        run("just", "e2e-harness")
        if sys.platform == "darwin":
            run("just", "test", "mac-ssh")
    tests = persistence_tests()
    selected = [tests[key] for key in args.cases if key in tests]
    if any(key.startswith("GIT-") for key in args.cases):
        selected.append("git_summary_matches_native_workspace_rows")
    if selected:
        run("cargo", "test", "--locked", "-p", "jam", "--test", "persistence", "--", "--exact", *selected)
    if not args.cases or any(owners[key] == "native" for key in args.cases):
        run("just", "test", "native")
    external = [key for key in args.cases if owners[key] == "desktop"]
    if external or not args.cases:
        desktop(external)


if __name__ == "__main__":
    main()
