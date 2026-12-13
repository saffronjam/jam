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
| `just test native` | Run native GTK or AppKit controls and window checks |
| `just verify TAB-001` | Run one scenario by its coverage ID |
| `just design list` | Browse the [design references](design/README.md) and available screenshot cases |
| `just verify` | Run local checks, native tests and the installed desktop suite |
| `just remote-build` | Build both Linux server architectures |
| `just bundle` | Package the app with its remote servers |

[Architecture](architecture.md) · [Protocol](protocol.md) · [Desktop acceptance suite](../e2e/README.md) · [MIT license](../LICENSE) · [Dependency licenses](dependencies.md)
