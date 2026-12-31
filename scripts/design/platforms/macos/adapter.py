"""Capture the shipped preview or build a service-isolated host from the pinned tag."""
from contextlib import nullcontext
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import time
import uuid

from .native import terminal_snapshot

HERE = Path(__file__).resolve().parent
RELEASE = json.loads((HERE / "release.json").read_text())
ROOT = HERE.parents[3]


def run(args, **kw):
    return subprocess.run(args, check=True, **kw)


class Adapter:
    def __init__(self, work, cases, revision):
        if sys.platform != "darwin":
            raise ValueError("macOS capture requires a Mac. The checked-in gallery opens offline on Linux.")
        self.work = work
        self.revision = revision
        if revision == RELEASE["commit"]:
            installed = Path(os.environ.get("JAM_DESIGN_APP", Path.home() / "Applications/Jam.app"))
            manifest = installed / "Contents/Resources/release.json"
            if not manifest.is_file() or "v" + json.loads(manifest.read_text())["version"] != RELEASE["tag"]:
                raise ValueError(f"Set JAM_DESIGN_APP to a Jam.app for {RELEASE['tag']}")
        else:
            # Exclude uncommitted edits and build all bundled binaries from one revision.
            checkout = work / "checkout"
            run(["git", "clone", "--local", "--quiet", "--no-checkout", ROOT, checkout])
            run(["git", "checkout", "--quiet", "--detach", revision], cwd=checkout)
            run(["just", "build"], cwd=checkout)
            installed = checkout / "build/Jam.app"
        policy = json.loads(subprocess.check_output(
            ["git", "show", revision + ":scripts/macos-toolchain.json"], cwd=ROOT, text=True))
        self.sdk = policy["sdk"]
        self.target = policy["deployment_target"]
        self.environment = {"macos": subprocess.check_output(["sw_vers", "-productVersion"], text=True).strip(),
                            "build": subprocess.check_output(["sw_vers", "-buildVersion"], text=True).strip(),
                            "arch": os.uname().machine, "sdk": self.sdk}
        # ScreenCaptureKit permits current-process capture without desktop-recording access.
        width, height = max(c["width"] for c in cases), max(c["height"] for c in cases)
        sdk = subprocess.check_output(["xcrun", "--sdk", "macosx" + self.sdk, "--show-sdk-path"], text=True).strip()
        self.sdk_path = sdk
        probe = ("import AppKit\nif #available(macOS 14.4, *), let s = NSScreen.main, "
                 "s.backingScaleFactor == 2, s.visibleFrame.width >= " + str(width) +
                 ", s.visibleFrame.height >= " + str(height) + " { exit(0) }; exit(1)")
        if subprocess.run(["xcrun", "swift", "-sdk", sdk, "-e", probe]).returncode != 0:
            raise ValueError(f"Capture needs an active 2x display with {width} x {height} usable points on macOS 14.4+")
        self.cli = installed / "Contents/Resources/bin/jam"
        self.apps = {}
        for source in sorted({"shipped" if c["source"] == "native" else c["source"] for c in cases}):
            app = work / (source + ".app")
            if source == "shipped":
                shutil.copytree(installed, app, symlinks=True)
            else:
                (app / "Contents/MacOS").mkdir(parents=True)
                for name in ("agent-icons", "file-preview", "machine-icons", "release.json"):
                    src = installed / "Contents/Resources" / name
                    dst = app / "Contents/Resources" / name
                    dst.parent.mkdir(exist_ok=True)
                    if name == "release.json" and not src.exists():
                        continue
                    if src.is_dir():
                        shutil.copytree(src, dst, symlinks=True)
                    else:
                        shutil.copyfile(src, dst)
                self.build(app)
            plist = app / "Contents/Info.plist"
            info = plistlib.loads((installed / "Contents/Info.plist").read_bytes())
            info["CFBundleIdentifier"] = "dev.saffronjam.design." + source
            plist.write_bytes(plistlib.dumps(info))
            run(["codesign", "--force", "--sign", "-", app], stdout=subprocess.DEVNULL)
            self.apps[source] = app

    def build(self, app):
        src = self.work / "source"
        src.mkdir()
        prefix = "apps/macos/Sources/"
        files = subprocess.check_output(["git", "ls-tree", "-r", "--name-only", self.revision, prefix],
                                        cwd=ROOT, text=True).splitlines()
        for name in files:
            dst = src / Path(name).name
            dst.write_bytes(subprocess.check_output(["git", "show", self.revision + ":" + name], cwd=ROOT))
        # Apply the versioned launch and data seams to disposable release sources.
        run(["git", "apply", "--no-index", "--whitespace=nowarn", HERE / "fixture.patch"], cwd=src)
        (src / "module.modulemap").write_text('module CJam { header "jam.h" export * }\n')
        sdk = self.sdk_path
        run(["xcrun", "clang", "-isysroot", sdk, "-mmacosx-version-min=" + self.target, "-I", src, "-c", HERE / "Offline.c", "-o", src / "offline.o"])
        # Link just the production source layout and its C bridge. The rest of
        # the service boundary stays offline, including the terminal and SSH.
        objects = [src / "offline.o"]
        if "jam_source_layout" in (src / "jam.h").read_text():
            (src / "layout.rs").write_text(
                '#[path = "../checkout/crates/jam-core/src/file_preview/source.rs"] mod structure;\n'
                'use structure::layout;\n'
                '#[path = "../checkout/crates/jam-native/src/source.rs"] mod source;\n')
            run(["rustc", "--edition=2024", "--crate-type=staticlib", src / "layout.rs",
                 "-o", src / "liblayout.a"], cwd=self.work / "checkout")
            objects.append(src / "liblayout.a")
        arch = os.uname().machine
        run(["xcrun", "swiftc", "-sdk", sdk, "-target", arch + "-apple-macos" + self.target, "-suppress-warnings", "-whole-module-optimization", "-Onone", "-I", src,
             *sorted(src.glob("*.swift")), *sorted(HERE.glob("*.swift")), *objects,
             "-o", app / "Contents/MacOS/Jam"], timeout=240)

    def matches(self, reference, capture, case):
        binary = self.work / "compare"
        if not binary.exists():
            run(["xcrun", "clang", "-O2", HERE / "compare.c", "-framework", "CoreGraphics",
                 "-framework", "ImageIO", "-framework", "CoreFoundation", "-o", binary])
        result = subprocess.run([binary, reference, capture, "480" if case.get("motion") else "0"])
        if result.returncode not in (0, 1):
            raise ValueError(f"Unable to decode {capture}")
        return result.returncode == 0

    def capture(self, case, output):
        home = self.work / case["id"]
        home.mkdir(mode=0o700)
        (home / "state").mkdir(mode=0o700)
        suite = "dev.saffronjam.design." + uuid.uuid4().hex
        env = dict(PATH="/usr/bin:/bin", HOME=str(home), CFFIXED_USER_HOME=str(home),
                   TMPDIR=str(home), XDG_CONFIG_HOME=str(home / "config"), XDG_DATA_HOME=str(home),
                   JAM_STATE_DIR=str(home / "state"), JAM_SOCKET=str(home / "socket"), JAM_DEFAULTS_SUITE=suite,
                   JAM_CAPTURE_ISOLATED="1", CODEX_HOME=str(home / "codex"), CLAUDE_CONFIG_DIR=str(home / "claude"),
                   LANG="en_US.UTF-8", TZ="UTC", DESIGN_SCENE=str(home / "scene.json"),
                   DESIGN_FIXTURES=str(HERE.parents[1] / "fixtures"), DESIGN_OUTPUT=str(output))
        (home / "scene.json").write_text(json.dumps(case))
        source = case["source"]
        app = self.apps["shipped" if source == "native" else source]
        args = [app / "Contents/MacOS/Jam", "--preview", "--capture-demo", output,
                "-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-AppleInterfaceStyle", "Dark",
                "-NSQuitAlwaysKeepsWindows", "NO", "-ApplePersistenceIgnoreState", "YES",
                "-NSInsertionPointBlinkPeriodOn", "1000000", "-NSInsertionPointBlinkPeriodOff", "0"]
        try:
            preparation = nullcontext([])
            if source == "native":
                preparation = terminal_snapshot(app, self.cli, home, env, case["actions"])
            with preparation as extra:
                for attempt in range(3):
                    result = subprocess.run(args + extra, env=env, cwd=home, timeout=30, text=True,
                                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                    if result.returncode == 0 and output.is_file():
                        break
                    transient = source == "fixture" and any(message in result.stdout for message in (
                        "Lost window focus during capture", "Menu dismissed before capture"))
                    if not transient or attempt == 2:
                        raise ValueError(f"{case['id']}: capture exited {result.returncode}\n{result.stdout.strip()}")
                    print(f"{case['id']}: reopening the fixture after the window lost focus", flush=True)
                    time.sleep(.25)
        finally:
            subprocess.run(["defaults", "delete", suite], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def reference_case(case, revision=None):
    if case["id"] == "menus.machine" and revision != RELEASE["commit"]:
        # The menu opens down from the footer. Let the screen edge keep the
        # entire panel inside the window, even on a taller display.
        return dict(case, position="bottom")
    # The pinned macOS release presented preparation errors in a toast.
    if revision == RELEASE["commit"] and case["id"] == "upgrades.error":
        return dict(case, sheet=False)
    if revision != RELEASE["commit"] and case["actions"] and case["actions"][0].split()[0] == "find":
        return dict(case, source="native")
    return case
