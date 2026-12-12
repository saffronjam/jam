#!/usr/bin/env bash
# Sign a verified build for publication using the dedicated Android keystore.
set -euo pipefail
tag=${1:?expected a vMAJOR.MINOR.PATCH tag}
apk=${2:?expected the unsigned APK path}
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
tools="${ANDROID_HOME:?}/build-tools/36.0.0"
badging=$("$tools/aapt" dump badging "$apk")
grep -Fq "versionName='${tag#v}'" <<< "$badging"

private=$(mktemp -d)
trap 'rm -rf "$private"' EXIT
base64 --decode <<< "${JAM_ANDROID_KEYSTORE_BASE64:?}" > "$private/release.p12"
unset JAM_ANDROID_KEYSTORE_BASE64
"$tools/apksigner" sign --ks "$private/release.p12" --ks-key-alias jam \
  --ks-pass env:JAM_ANDROID_KEYSTORE_PASSWORD --v4-signing-enabled false \
  --out "$private/signed.apk" "$apk"
certificate=$("$tools/apksigner" verify --print-certs "$private/signed.apk")
grep -Fxq 'Signer #1 certificate SHA-256 digest: 182ca057b404dd3b255eed4ede5aa1f936c303690c7c5133fdea61ba32f8d034' <<< "$certificate"
"$tools/zipalign" -c -P 16 4 "$private/signed.apk"
mkdir -p build/release
install -m 0644 "$private/signed.apk" "build/release/Jam-$tag-android-arm64.apk"
