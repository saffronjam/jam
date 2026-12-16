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
fixture=false
if [[ $# == 1 && $1 == --fixture-services && $mode != package ]]; then
  fixture=true
  set -- --features jam-core/fixture-services
elif [[ $# != 0 ]]; then
  echo 'Usage: build-macos.sh [--compile-only [--fixture-services] | --package-only | --fixture-services]' >&2
  exit 2
fi
package_args=(--release --prebuilt-server)
if [[ $mode != package ]]; then
  python3 scripts/bootstrap.py
  export PATH="$PWD/.cache/zig:$HOME/.cargo/bin:$PATH"
  # The fixture Swift object depends only on the checked-in C header.
  # Build it alongside Rust and wait for both before linking any variant.
  swift_pid=
  if [[ $fixture == true ]]; then
    swift_dir=${JAM_FIXTURE_SWIFT_DIR:-"$PWD/build/fixture-swift"}
    mkdir -p "$swift_dir" apps/macos/.build/release
    flags=(-sdk "$SDKROOT" -target "$(uname -m)-apple-macos$MACOSX_DEPLOYMENT_TARGET")
    if [[ -z ${JAM_FIXTURE_SWIFT_DIR:-} || ! -f $swift_dir/Jam.o ]]; then
      printf 'module CJam { header "%s/apps/macos/Sources/CJam/include/jam.h" export * }\n' "$PWD" > "$swift_dir/module.modulemap"
      xcrun swiftc "${flags[@]}" -swift-version 5 -parse-as-library -whole-module-optimization \
        -Onone -module-name Jam -I "$swift_dir" -emit-object apps/macos/Sources/Jam/*.swift \
        -o "$swift_dir/Jam.tmp.o" &
      swift_pid=$!
      trap 'wait "$swift_pid" || true' EXIT
    fi
  fi
  cargo build --release --workspace --locked --lib --bins --example snapshot_fixture "$@"
  export JAM_NATIVE_LIB_DIR="$PWD/target/release"
  if [[ $fixture == true ]]; then
    if [[ -n $swift_pid ]]; then
      trap - EXIT
      wait "$swift_pid"
      mv "$swift_dir/Jam.tmp.o" "$swift_dir/Jam.o"
    fi
    # Some Command Line Tools releases substitute the minimum OS for the
    # selected SDK in LC_BUILD_VERSION. Pass the pinned SDK to the linker.
    xcrun swiftc "${flags[@]}" "$swift_dir/Jam.o" -L "$JAM_NATIVE_LIB_DIR" -ljam_native -lc++ \
      -framework Metal -framework QuartzCore -framework CoreGraphics -framework CoreText \
      -framework Security -framework SystemConfiguration \
      -Xlinker -platform_version -Xlinker macos -Xlinker "$MACOSX_DEPLOYMENT_TARGET" \
      -Xlinker "$(xcrun --sdk "$SDKROOT" --show-sdk-version)" -o apps/macos/.build/release/Jam
  else
    # SwiftPM does not track the external Rust static library.
    touch apps/macos/Sources/CJam/shim.c
    (cd apps/macos && swift build -c release)
  fi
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
