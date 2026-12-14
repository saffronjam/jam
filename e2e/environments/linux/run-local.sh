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
  echo 'Pass --all or one or more test IDs' >&2
  exit 2
fi
if [[ $# == 1 && $1 == --all ]]; then
  cases=(e2e/tests/test_acceptance.py)
  native=(e2e/native_checks/test_linux_terminal.py e2e/native_checks/test_linux_machine.py)
  selection=()
else
  for id in "$@"; do
    cases+=("e2e/tests/test_acceptance.py::test_user_journey[$id]")
  done
fi
/opt/atspi/bin/uv run --project e2e --locked pytest -c e2e/pyproject.toml \
  "${cases[@]}" "${native[@]}" "${options[@]}" \
  "${selection[@]}" --junitxml=e2e/artifacts/linux-terminal/results.xml
