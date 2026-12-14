#!/bin/bash
# Keep the signed app and all scenario data out of the clean boot snapshot.
set -euo pipefail

image="$PWD/.cache/debian-bookworm-arm64.qcow2"
template="$RUNNER_TEMP/clean-guest"
archive="$RUNNER_TEMP/guest.tar.zst"

# Download the pinned disk while Homebrew prepares the emulator. Both
# must succeed before the bundle can reference the verified image.
prepare() {
    python3 e2e/fixtures/fetch_vm_image.py "$image" &
    local download=$!
    if [[ "$1" == prepare ]]; then
        bash scripts/e2e/setup-harness.sh --guest
    elif ! command -v qemu-system-aarch64 >/dev/null; then
        brew install qemu
    fi
    wait "$download"
}

case "$1" in
  prepare)
    prepare "$1"
    ;;
  boot)
    prepare "$1"
    root=$(mktemp -d /tmp/jam-boot.XXXXXXXX)
    trap 'rm -rf "$root"' EXIT
    mkdir -m 700 "$template" "$root/home"
    python3 e2e/fixtures/vm_service.py --checkpoint-only --root "$root" --template "$template" \
      --ready "$root/ready" --image "$image" --qemu "$(command -v qemu-system-aarch64)" \
      --qemu-img "$(command -v qemu-img)" \
      --firmware "${QEMU_FIRMWARE:-$(brew --prefix qemu)/share/qemu/edk2-aarch64-code.fd}"
    qemu-system-aarch64 --version > "$template/qemu-version"
    tar -C "$template" -cf - disk.qcow2 seed.iso host-key.pub id_ed25519 qemu-version | zstd -T2 -1 > "$archive"
    ;;
  restore)
    # build_bundle created the private template directory and checked the
    # Debian image digest. Retain the SSH key's mode across artifact transfer.
    test -d "$template" && test ! -e "$template/disk.qcow2" || exit 1
    zstd -qd "$archive"
    tar -C "$template" -xf "${archive%.zst}"
    qemu-system-aarch64 --version | cmp - "$template/qemu-version"
    # The producer's checkout can be mounted at a different absolute path.
    qemu-img rebase -u -f qcow2 -F qcow2 -b "$image" "$template/disk.qcow2"
    ;;
  *) echo "Usage: $0 prepare|boot|restore" >&2; exit 2 ;;
esac
