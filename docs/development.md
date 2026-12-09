# Build from source

Install Python 3.11 or later, Rust through rustup, and [just](https://github.com/casey/just). The repository pins Rust and downloads a checksum-verified Zig toolchain.

- **macOS** requires Xcode 26.5 or Command Line Tools with macOS SDK 26.5. Local builds and CI use the same [SDK pin](../scripts/macos-toolchain.json).
- **Linux** requires an x86-64 Wayland desktop. For a native build, install GTK 4.14+, libadwaita 1.5+, and GStreamer base development packages, a C/C++ toolchain, and libclang. On Fedora Atomic, `just dev` can build with rootless Podman and launch on the host. Terminal rendering uses Vulkan, formatted previews use WebKitGTK 6.0, and video playback uses GTK’s GStreamer backend.

Run this from the checkout to build and launch Jam.

```sh
just dev
```

On Linux, this reuses available server bundles. Use `just dev --build-remote-bundles` to build missing bundles when testing SSH setup.

| Command | Purpose |
| --- | --- |
| `just check` | Run workspace tests, lint, formatting checks, and the app build on macOS |
| `just test core` | Run the Rust core, client, and CLI tests |
| `just preview` | Open the macOS UI preview |
| `just test mac-ui` | Run foreground macOS window and input checks |
| `just linux-ui-test` | Run Linux desktop tests in a private KWin session |
| `just design list` | Browse the [design references](design/README.md) and available screenshot cases |
| `just linux-ui-parity` | Run the full Linux suite with SSH and signed update fixtures |
| `just remote-build` | Build both Linux server architectures |
| `just bundle` | Package the app with its remote servers |

[Architecture](architecture.md) · [Protocol](protocol.md) · [Desktop acceptance suite](../e2e/README.md) · [MIT license](../LICENSE) · [Dependency licenses](dependencies.md)
