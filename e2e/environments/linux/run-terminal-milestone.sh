#!/usr/bin/env bash
set -euo pipefail
cd /work
options=(--platform linux --app /work/build/linux/bin/Jam
         --cli /work/build/linux/bin/jam --daemon /work/build/linux/bin/jamd
         --artifacts-dir /work/e2e/artifacts/linux-terminal)
cases=()
selection=(--allow-subset)
if [[ -n ${JAM_UI_FIXTURE_BUNDLE:-} ]]; then
  options+=(--fixture-bundle "$JAM_UI_FIXTURE_BUNDLE")
fi
native=()
if (( $# == 0 )); then
  native+=(e2e/native_checks/test_linux_terminal.py)
  set -- TERM-001 INPUT-001 TERM-006 TERM-007 TERM-009 TERM-010 KEY-001 IME-001 IME-002 SCALE-001
fi
if [[ " $* " == *" REMOTE-014 "* || " $* " == " --all " ]]; then
  native+=(e2e/native_checks/test_linux_machine.py)
fi
if [[ $# == 1 && $1 == --all ]]; then
  cases=(e2e/tests/test_acceptance.py)
  selection=()
else
  for id in "$@"; do
    cases+=("e2e/tests/test_acceptance.py::test_user_journey[$id]")
  done
fi
/opt/atspi/bin/uv run --project e2e --locked pytest -c e2e/pyproject.toml \
  "${cases[@]}" "${native[@]}" "${options[@]}" \
  "${selection[@]}" --junitxml=e2e/artifacts/linux-terminal/results.xml
