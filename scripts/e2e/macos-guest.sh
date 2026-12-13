#!/bin/bash
# Keep the signed app and all scenario data out of the clean boot snapshot.
set -euo pipefail

image="$PWD/.cache/debian-bookworm-arm64.qcow2"
template="$RUNNER_TEMP/clean-guest"
archive="$RUNNER_TEMP/guest.tar.zst"
case "$1" in
  boot)
    python3 e2e/fixtures/fetch_vm_image.py "$image"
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
    zstd -dc "$archive" | tar -C "$template" -xf -
    qemu-system-aarch64 --version | cmp - "$template/qemu-version"
    # The producer's checkout can be mounted at a different absolute path.
    qemu-img rebase -u -f qcow2 -F qcow2 -b "$image" "$template/disk.qcow2"
    ;;
  *) echo "Usage: $0 boot|restore" >&2; exit 2 ;;
esac
