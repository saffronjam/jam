"""Determine whether the system WebKit can display a page in the acceptance desktop."""

import resource
import signal
import sys

resource.setrlimit(resource.RLIMIT_CORE, (0, 0))

try:
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("WebKit", "6.0")
    from gi.repository import GLib, Gtk, WebKit
except (ImportError, ValueError) as error:
    print(f"Linux desktop acceptance requires WebKit introspection: {error}", file=sys.stderr)
    sys.exit(2)


def main():
    signal.alarm(10)
    Gtk.init()
    loop = GLib.MainLoop()
    view = WebKit.WebView()
    view.connect("notify::title", lambda *_: loop.quit() if view.get_title() == "Fixture" else None)
    view.connect("web-process-terminated", lambda *_: loop.quit())
    view.load_html("<title>Fixture</title>", None)
    loop.run()
    return int(view.get_title() != "Fixture")


if __name__ == "__main__":
    sys.exit(main())
