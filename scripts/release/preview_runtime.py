"""Stage the runtime-loaded desktop preview modules from the Ubuntu release builder."""
from pathlib import Path
import shutil
import subprocess
import sysconfig


def stage(prefix):
    lib = Path("/usr/lib") / sysconfig.get_config_var("MULTIARCH")
    webkit = lib / "webkitgtk-6.0"
    args = []

    def module(source, destination):
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination)
        args.extend(("--deploy-deps-only", destination))

    # WebKit's release build has a compiled-in helper directory. We enter the
    # AppDir prefix before creating the GUI and expose it read-only to WebKit.
    # Preserve the literal's length: WebKit also stores its length in the ELF.
    library = lib / "libwebkitgtk-6.0.so.4"
    binary = library.read_bytes()
    old = bytes(webkit)
    # Bubblewrap also uses this literal as a sandbox mount destination. Keep
    # it directly below the sandbox root, outside the read-only system /lib.
    relative = b"./jam-webkit"
    (prefix / "jam-webkit").symlink_to("lib/webkitgtk-6.0")
    replacement = b"." + b"/" * (len(old) - len(relative)) + relative[1:]
    if old + b"\x00" not in binary:
        raise ValueError(f"WebKit helper directory not found in {library}")
    target = prefix / "lib" / library.name
    target.parent.mkdir(exist_ok=True)
    target.write_bytes(binary.replace(old, replacement))
    args.extend(("--deploy-deps-only", target))
    for helper in sorted(webkit.glob("WebKit*Process")):
        module(helper, prefix / "lib" / webkit.name / helper.name)
    injected = webkit / "injected-bundle/libwebkitgtkinjectedbundle.so"
    module(injected, prefix / "lib" / webkit.name / "injected-bundle" / injected.name)

    media = Path("gtk-4.0/4.0.0/media/libmedia-gstreamer.so")
    module(lib / media, prefix / "lib" / media)
    # linuxdeploy excludes ALSA by default, but the bundled libav decoder links it.
    module(lib / "libasound.so.2", prefix / "lib/libasound.so.2")
    for name in ("app", "audioconvert", "audiofx", "audioparsers", "audioresample", "autodetect",
                 "coreelements", "gio", "isomp4", "libav", "matroska", "opus", "playback",
                 "pulseaudio",
                 "typefindfunctions", "videoconvertscale", "volume", "vorbis", "vpx"):
        plugin = Path("gstreamer-1.0") / f"libgst{name}.so"
        module(lib / plugin, prefix / "lib" / plugin)
    module(lib / "gstreamer1.0/gstreamer-1.0/gst-plugin-scanner", prefix / "libexec/gst-plugin-scanner")
    for decoder in ("aomdec", "libde265"):
        plugin = Path("libheif/plugins") / f"libheif-{decoder}.so"
        module(lib / plugin, prefix / "lib" / plugin)

    # Used by GLib's byte-based type detection independently of the host MIME database.
    mime = prefix / "share/mime"
    mime.mkdir(parents=True, exist_ok=True)
    shutil.copy2("/usr/share/mime/mime.cache", mime)
    return args
