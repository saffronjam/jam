#!/usr/bin/env bash
set -euo pipefail
cd /work
options=(--platform linux --app /work/build/linux/bin/Jam
         --cli /work/build/linux/bin/jam --daemon /work/build/linux/bin/jamd
         --artifacts-dir /work/e2e/artifacts/linux-terminal)
cases=()
for id in TERM-001 TERM-002 TERM-006 TERM-007 TERM-009 TERM-010 KEY-002 IME-001 IME-002 SCALE-001; do
  cases+=("e2e/tests/test_acceptance.py::test_user_journey[$id]")
done
/opt/atspi/bin/uv run --project e2e --locked pytest -c e2e/pyproject.toml \
  "${cases[@]}" e2e/native_checks/test_linux_terminal.py "${options[@]}" \
  --allow-subset --junitxml=e2e/artifacts/linux-terminal/results.xml
