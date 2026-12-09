#!/usr/bin/env python3
"""Build a GTK AppImage from the same desktop archive used by the installer tests."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request

from preview_runtime import stage as stage_preview_runtime

ROOT = Path(__file__).resolve().parents[2]
TOOLS = {
    "linuxdeploy": ("linuxdeploy/linuxdeploy", "1-alpha-20251107-1", "linuxdeploy-x86_64.AppImage",
                    "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"),
    "appimagetool": ("AppImage/appimagetool", "1.9.1", "appimagetool-x86_64.AppImage",
                     "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"),
    "runtime-x86_64": ("AppImage/type2-runtime", "20251108", "runtime-x86_64",
                       "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"),
}


def tool(name):
    repo, tag, asset, expected = TOOLS[name]
    cache = ROOT / ".cache/appimage"
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / name
    if not path.exists():
        url = f"https://github.com/{repo}/releases/download/{tag}/{asset}"
        with tempfile.TemporaryDirectory(dir=cache) as directory:
            download = Path(directory) / name
            with urllib.request.urlopen(url, timeout=120) as response, download.open("wb") as stream:
                shutil.copyfileobj(response, stream)
            if hashlib.sha256(download.read_bytes()).hexdigest() != expected:
                raise ValueError(f"{name} download checksum mismatch")
            download.replace(path)
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise ValueError(f"Unexpected {name} checksum")
    path.chmod(0o755)
    return path


def build(archive, output):
    with tempfile.TemporaryDirectory() as work:
        appdir = Path(work) / "Jam.AppDir"
        with tarfile.open(archive, "r:gz") as payload:
            payload.extractall(work, filter="data")
        appdir.mkdir()
        prefix = appdir / "usr"
        (Path(work) / "Jam").rename(prefix)
        # Keep the original server and CLI independent of patched GUI libraries.
        binaries = Path(work) / "server-bin"
        binaries.mkdir()
        for name in ("jam", "jamd"):
            (prefix / "bin" / name).rename(binaries / name)
        with archive.open("rb") as stream:
            (appdir / "server-id").write_text(hashlib.file_digest(stream, "sha256").hexdigest() + "\n")

        desktop = Path(work) / "dev.saffronjam.Jam.desktop"
        desktop.write_text("[Desktop Entry]\nType=Application\nName=Jam\nExec=Jam\n"
                           "Icon=dev.saffronjam.Jam\nTerminal=false\nCategories=System;TerminalEmulator;\n")
        # GTK loads image decoders at runtime. Use sonames in the cache so
        # GModule finds them through the bundled library search path on any host.
        def pixbuf_setting(name):
            return subprocess.check_output(["pkg-config", f"--variable={name}", "gdk-pixbuf-2.0"],
                                           text=True).strip()

        modules = Path(pixbuf_setting("gdk_pixbuf_moduledir"))
        loaders = sorted(modules.glob("libpixbufloader-*.so"))
        if modules / "libpixbufloader-svg.so" not in loaders:
            raise ValueError("Install the librsvg pixbuf loader to package the Jam icons")
        cache = subprocess.check_output([pixbuf_setting("gdk_pixbuf_query_loaders"), *loaders], text=True)
        (prefix / "share/jam/pixbuf-loaders.cache").write_text(cache.replace(f'"{modules}/', '"'))
        loader_args = [arg for loader in loaders for arg in ("--library", loader)]
        runtime_args = stage_preview_runtime(prefix)
        env = dict(os.environ, ARCH="x86_64", NO_STRIP="1")
        subprocess.run([tool("linuxdeploy"), "--appimage-extract-and-run", "--appdir", appdir,
                        "-d", desktop, "-i", prefix / "share/icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg",
                        *runtime_args, *loader_args, "--custom-apprun", ROOT / "scripts/release/AppRun"], env=env, check=True)
        for binary in binaries.iterdir():
            binary.rename(prefix / "bin" / binary.name)
        schemas = prefix / "share/glib-2.0/schemas"
        schemas.mkdir(parents=True)
        for pattern in ("org.gtk.*.xml", "org.gnome.desktop.*.xml"):
            for xml in Path("/usr/share/glib-2.0/schemas").glob(pattern):
                shutil.copy2(xml, schemas)
        subprocess.run(["glib-compile-schemas", "--strict", schemas], check=True)
        shutil.copytree("/usr/share/icons/Adwaita", prefix / "share/icons/Adwaita", symlinks=True)
        # linuxdeploy collects the library notices. Include the artwork, schemas,
        # and runtime that we add separately on the Ubuntu release builder.
        docs = prefix / "share/doc"
        for package in ("adwaita-icon-theme", "gsettings-desktop-schemas", "shared-mime-info", "libwebkitgtk-6.0-4",
                        "libgtk-4-media-gstreamer", "gstreamer1.0-plugins-base", "gstreamer1.0-plugins-good",
                        "gstreamer1.0-libav", "libheif-plugin-libde265", "libheif-plugin-aomdec"):
            (docs / package).mkdir(exist_ok=True, parents=True)
            shutil.copyfile(Path("/usr/share/doc") / package / "copyright", docs / package / "copyright")
        shutil.copyfile(ROOT / "assets/third-party/AppImage-runtime-LICENSE.txt", docs / "AppImage-runtime-LICENSE.txt")
        subprocess.run([tool("appimagetool"), "--appimage-extract-and-run", "--no-appstream",
                        "--runtime-file", tool("runtime-x86_64"), appdir, output.resolve()],
                       env=env, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.archive, args.output)
