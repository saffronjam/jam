#!/usr/bin/env bash
# Each SSH test restores its own QEMU peer. Only the local suite owns the
# desktop and the test release HTTPS port. Never run two UI suites at once.
set -euo pipefail

app=$1
bundle=$2
.cache/e2e-bootstrap/bin/uv sync --project e2e --locked --extra transport
tests=(e2e/.venv/bin/python -m pytest -c e2e/pyproject.toml
       --cli "$app/Contents/Resources/bin/jam" --daemon "$app/Contents/MacOS/jamd"
       --fixture-bundle "$bundle")

"${tests[@]}" e2e/transport -n 2 --max-worker-restart=0 --artifacts-dir e2e/artifacts/macos-ssh \
    --junitxml=e2e/artifacts/macos-ssh.xml &
transport=$!
status=0
# Check the installed CLI while the private guests start. This test creates
# its own signed upgrade and does not need to hold up every desktop batch.
python3 scripts/tests/upgrade_transaction.py --cli "$app/Contents/Resources/bin/jam" \
    --signing-key "$(dirname "$bundle")/trust/update-key.pem" || status=$?
"${tests[@]}" e2e/checks e2e/native_checks/test_macos_attachment.py \
    --app "$app" --platform macos --artifacts-dir e2e/artifacts/probe \
    --junitxml=e2e/artifacts/dependencies.xml || status=$?
wait "$transport" || status=$?
exit "$status"
