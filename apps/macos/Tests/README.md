# macOS tests

Run `just test` from the repository root for the Swift model, AppKit layout and offscreen WebKit checks, alongside the Rust and Python tests. `just test core` selects the core Rust crates. Both commands keep your desktop available.

`just test mac-ui` runs the foreground window, input and workspace checks in your current graphical session. The release workflow runs this suite as well. The full Appium acceptance suite has its own `just e2e` entry point.

The Command Line Tools toolchain does not include XCTest or Swift Testing. The test runner discovers `JamTests/*Tests.swift` and compiles them into one executable with assertions enabled. Each file defines a struct matching its filename and a `static func run() throws` entry point. Add new cases to these suites, or add a matching suite file; do not add individual just recipes.

The isolated app source dependencies are listed in `scripts/test.py`. These tests exercise application logic and AppKit layout without starting a daemon or opening the main app.
