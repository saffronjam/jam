#!/usr/bin/env bash
# Native input probes and installed-app tests use the same dialog observer.
set -euo pipefail

python3 -m venv .cache/e2e-bootstrap
.cache/e2e-bootstrap/bin/python -m pip install uv==0.13.5

if [[ "$RUNNER_OS" == macOS ]]; then
    # Resolve the shared dependencies of QEMU and Tesseract in one brew invocation.
    missing=()
    if [[ ${1:-} == --guest ]] && ! command -v qemu-system-aarch64 >/dev/null; then
        missing+=(qemu)
    fi
    if ! brew list openssl@3 >/dev/null 2>&1; then
        missing+=(openssl@3)
    fi
    if [[ ${E2E_OCR:-true} == true ]] && ! brew list tesseract >/dev/null 2>&1; then
        missing+=(tesseract)
    fi
    if (( ${#missing[@]} )); then
        brew install "${missing[@]}"
    fi
    if [[ ${E2E_OCR:-true} == true ]]; then
        ocr="$(brew --prefix tesseract)/bin"
        "$ocr/tesseract" --list-langs | grep -Fx eng
        echo "$ocr" >> "$GITHUB_PATH"
    fi
    echo "$(brew --prefix openssl@3)/bin" >> "$GITHUB_PATH"
fi
