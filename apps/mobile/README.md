# Jam for phones

In Machines, tap **+** beside the settings gear, enter a name and SSH destination such as `dev@lab-vm`, then confirm the port and optional private key. Connect your phone to the network that can reach the machine, including Tailscale when needed. Tap a machine to connect and open its workspaces. To switch hosts, tap the back arrow above the workspaces and choose another machine. Tap a machine again to retry a failed connection. Imported keys and trusted host fingerprints use platform secure storage. Opened machines keep independent SSH sessions and pane selections while you switch hosts or background the app. On Android, pressing Back from Machines backgrounds the app and keeps its sessions open. A surviving app process can reconnect using credentials held in memory. Terminating it clears those credentials.

The workspace tree shows activity in the left column and Git additions and deletions beside changed workspaces. Tap the usage chart beside Appearance to view the connected machine’s Claude and Codex accounts, usage windows, credits and available limit resets.

Hold a workspace or worktree, right-click with a mouse, or tap its **…** button to open the terminal, rename the workspace, change its tint or copy its path. Rename and tint are saved on the connected machine.

Each tab retains its split order. The arrows move between its panes. Tap a terminal to type, drag to move across the host-sized grid or through scrollback, and hold to copy or paste. Keyboard and rotation changes affect the local viewport. Appearance controls the Jam palette, System/Light/Dark color mode and terminal font size.

## Development

Use Flutter 3.50.2, the Rust toolchain pinned at the repository root and the project's Zig bootstrap. Run the following from the repository root on Linux or macOS.

```sh
python3 scripts/bootstrap.py
rustup target add aarch64-linux-android x86_64-linux-android
cd apps/mobile
flutter pub get
flutter analyze
flutter test
flutter run
```

Android builds need the Android SDK, NDK and JDK configured for Flutter. An x86-64 Pixel emulator works on Fedora. To build the installable Android debug APK, run the following in the mobile project.

```sh
flutter build apk --debug --target-platform android-arm64,android-x64
```

For iPhone or an Apple Silicon iPhone simulator, use Xcode on macOS and install the matching Rust standard libraries from the repository root.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd apps/mobile
flutter pub get
flutter build ios --simulator
```

Flutter's native asset hook builds the phone mirror in `apps/mobile/native` with the same Ghostty revision, frame extraction and synchronized drawing used by the desktop clients in `crates/jam-vt`. The app requests Jam state, terminal attachments and input over SSH-forwarded Unix sockets. It never acquires the GUI lease, focuses a server pane or sends terminal dimensions.

## Android releases

The GitHub release workflow builds an ARM64 APK with the version from the root Cargo workspace. The Android version code is `major × 1,000,000 + minor × 1,000 + patch`. A build-only workflow run produces the unsigned artifact. When publishing an annotated release tag, the workflow signs the APK, verifies its certificate and adds it to the release downloads and checksums.

The publisher reads two GitHub Actions secrets in the tag-restricted `release` environment. `JAM_ANDROID_KEYSTORE_BASE64` contains the base64-encoded PKCS#12 keystore with alias `jam`. `JAM_ANDROID_KEYSTORE_PASSWORD` unlocks that keystore and key. Use the same key for each release so existing installations can update.
