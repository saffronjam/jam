#!/usr/bin/env bash
# Build the unsigned phone APK. The release key is only needed by the publisher.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
IFS=. read -r major minor patch <<< "$version"
if ! [[ "$version" =~ ^(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})$ ]]; then
  echo "Android requires a stable release version with minor and patch below 1000" >&2
  exit 1
fi
code=$((major * 1000000 + minor * 1000 + patch))
if ((code < 1 || code > 2100000000)); then
  echo "Android version code out of range: $code" >&2
  exit 1
fi

tools="${ANDROID_HOME:?}/build-tools/36.0.0"
cd apps/mobile
flutter pub get --enforce-lockfile
flutter build apk --no-pub --release --target-platform android-arm64 \
  --build-name="$version" --build-number="$code"
apk=build/app/outputs/flutter-apk/app-release.apk
badging=$("$tools/aapt" dump badging "$apk")
grep -Fq "package: name='dev.saffronjam.jam_mobile' versionCode='$code' versionName='$version'" <<< "$badging"
grep -Fxq "native-code: 'arm64-v8a'" <<< "$badging"
for library in libapp.so libflutter.so libjam_mobile_vt.so; do
  unzip -tqq "$apk" "lib/arm64-v8a/$library"
done
"$tools/zipalign" -c -P 16 4 "$apk"
