#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ "${1:-}" != --toolchain-selected ]]; then
  exec python3 scripts/macos_toolchain.py -- bash scripts/release/build-macos.sh --toolchain-selected "$@"
fi
shift
mode=all
case "${1:-}" in
  --compile-only) mode=compile; shift ;;
  --package-only) mode=package; shift ;;
esac
if [[ $# == 1 && $1 == --fixture-services && $mode == all ]]; then
  set -- --features jam-core/fixture-services
elif [[ $# != 0 ]]; then
  echo 'Usage: build-macos.sh [--compile-only | --package-only | --fixture-services]' >&2
  exit 2
fi
package_args=(--release --prebuilt-server)
if [[ $mode != package ]]; then
  python3 scripts/bootstrap.py
  export PATH="$PWD/.cache/zig:$HOME/.cargo/bin:$PATH"
  cargo build --release --workspace --locked --lib --bins --example snapshot_fixture "$@"
  export JAM_NATIVE_LIB_DIR="$PWD/target/release"
  # SwiftPM does not track the external Rust static library.
  touch apps/macos/Sources/CJam/shim.c
  (cd apps/macos && swift build -c release)
  python3 scripts/release/notices.py
  if [[ $mode == compile || $(uname -m) == arm64 ]]; then
    python3 scripts/package-macos.py --produce-server
  else
    package_args=(--release)
  fi
fi
if [[ $mode == compile ]]; then exit 0; fi
# Both shipped server architectures must have produced readable snapshots.
for arch in aarch64 x86_64; do
  target/release/examples/snapshot_fixture verify "build/remote/$arch.snapshot"
done
python3 scripts/package-macos.py "${package_args[@]}"
mkdir -p build/release
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
ditto -c -k --sequesterRsrc --keepParent build/packaging/Jam.app "build/release/Jam-v${version}-macos-arm64.zip"
