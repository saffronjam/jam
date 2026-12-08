# Jam task runner. Run `just` to list every recipe.

set shell := ["bash", "-euo", "pipefail", "-c"]

root := justfile_directory()
export JAM_LAUNCH_DIRECTORY := invocation_directory()
export PATH := root + "/.cache/zig:" + env("HOME") + "/.cargo/bin:" + env("PATH")

[private]
default:
    @just --list --unsorted

[doc('Set up Zig')]
[private]
bootstrap:
    python3 scripts/bootstrap.py

[doc('Build macOS app')]
[group('build')]
[macos]
build: bootstrap
    python3 scripts/macos_toolchain.py -- just _build-macos

[doc('Build Linux app')]
[group('build')]
[linux]
build: _linux-desktop
    python3 scripts/package-linux.py --dev-servers available

[linux]
[private]
_linux-desktop: bootstrap
    bash scripts/build-linux-desktop

[private]
_build-macos:
    cargo build --workspace --locked
    # Make SwiftPM relink Rust changes through its dependency graph.
    touch apps/macos/Sources/CJam/shim.c
    cd apps/macos && swift build
    python3 scripts/package-macos.py

[doc('Build and launch')]
[group('dev')]
[macos]
dev: build
    open build/Jam.app --args --directory "$JAM_LAUNCH_DIRECTORY"

# OpenGL avoids GTK Vulkan swapchain warnings during interactive Wayland resizes.
[arg('server_mode', long="build-remote-bundles", value="required")]
[doc('Build and launch the Linux app; optionally build missing remote server bundles')]
[group('dev')]
[linux]
dev server_mode="available": _linux-desktop
    python3 scripts/package-linux.py --dev-servers {{ server_mode }}
    GSK_RENDERER="${GSK_RENDERER:-gl}" exec build/linux/bin/Jam --directory "$JAM_LAUNCH_DIRECTORY"

[doc('Launch UI preview')]
[group('dev')]
[macos]
preview: build
    open build/Jam.app --args --preview

[doc('Run tests')]
[group('check')]
test mode="all" remote="": bootstrap
    python3 scripts/test.py {{ quote(mode) }} {{ quote(remote) }}

[doc('Lint Rust')]
[group('check')]
lint: bootstrap
    cargo clippy --workspace --all-targets --locked -- -D warnings

[doc('Check formatting')]
[group('check')]
format-check:
    just --fmt --check
    cargo fmt --all -- --check
    if [[ "$(uname -s)" == Darwin ]]; then xcrun swift-format lint --strict apps/macos/Sources/Jam/*.swift apps/macos/Tests/JamTests/*.swift apps/macos/Tests/JamUITests/*.swift apps/macos/Package.swift; fi

[doc('Run workspace tests, lint and formatting checks, plus the app build on macOS')]
[group('check')]
check: test lint format-check
    if [[ "$(uname -s)" == Darwin ]]; then just build; fi

[doc('Check Linux in Docker')]
[group('check')]
linux-check:
    ./scripts/linux-check

[doc('Run the Linux desktop terminal journeys in local headless KWin')]
[group('check')]
[positional-arguments]
linux-ui-test *cases: bootstrap
    bash scripts/linux-ui-test "$@"

[doc('Build signed fixtures from HEAD and run the complete Linux desktop suite locally')]
[group('check')]
[positional-arguments]
linux-ui-parity *cases: bootstrap
    bash scripts/linux-ui-test --with-release-fixtures "$@"

[doc('Measure resize performance')]
[group('check')]
benchmark-resize: bootstrap
    cargo run --locked -p jam-render --example resize_bench

[doc('Measure tab performance')]
[group('check')]
benchmark-tabs: bootstrap
    cargo build --locked -p jam --bin jamd
    cargo run --locked -p jam-render --example tab_bench

[doc('Build Linux servers')]
[group('build')]
remote-build: bootstrap
    mkdir -p build/remote
    cargo run --locked -p jam-core --example snapshot_fixture -- write build/remote/local.snapshot
    ./scripts/remote-build

[doc('Package app and servers')]
[group('build')]
bundle: remote-build build

[doc('Manage local daemon')]
[group('dev')]
daemon action="status":
    #!/usr/bin/env bash
    set -euo pipefail
    action={{ quote(action) }}
    case "$action" in
      start|restart|stop|status) ;;
      *) echo "Usage: just daemon [start|stop|restart|status]" >&2; exit 2 ;;
    esac
    if [[ "$action" == start || "$action" == restart || ! -x target/debug/jam ]]; then
      just bootstrap
      cargo build --locked -p jam
    fi
    python3 scripts/daemon.py "$action"

[doc('Run external desktop acceptance tests (requires installed app and native driver)')]
[group('check')]
e2e *args:
    uv run --project e2e --locked pytest -c e2e/pyproject.toml e2e/tests {{ args }}

[doc('Check E2E harness isolation and failure policy without launching Jam')]
[group('check')]
e2e-harness:
    uv run --project e2e --locked pytest -c e2e/pyproject.toml e2e/harness --allow-subset
    cd e2e && uv run --locked python -m jam_e2e.catalog --check

[doc('List, get, capture or check design references')]
[group('check')]
[positional-arguments]
design *args:
    @PYTHONDONTWRITEBYTECODE=1 python3 scripts/design/design.py "$@"
