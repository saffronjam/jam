#!/usr/bin/env bash
# Native input probes and installed-app tests use the same dialog observer.
set -euo pipefail

python3 -m venv .cache/e2e-bootstrap
.cache/e2e-bootstrap/bin/python -m pip install uv==0.13.5

if [[ "$RUNNER_OS" == macOS ]]; then
    brew list openssl@3 >/dev/null 2>&1 || brew install openssl@3
    brew list tesseract >/dev/null 2>&1 || brew install tesseract
    ocr="$(brew --prefix tesseract)/bin"
    "$ocr/tesseract" --list-langs | grep -Fx eng
    echo "$ocr" >> "$GITHUB_PATH"
    echo "$(brew --prefix openssl@3)/bin" >> "$GITHUB_PATH"
fi
