"""Observe AppKit through accessibility and deliver native WindowServer input.

One application instance per test. Observing an exited PID never launches a
replacement, including when a second process has the same bundle identifier.
"""
from pathlib import Path
import plistlib
import subprocess
import os
import signal
import time

import ApplicationServices as AX
from AppKit import NSRunningApplication, NSApplicationActivateIgnoringOtherApps, NSTextView, NSWorkspace
import CoreFoundation as CF
from Foundation import NSRunLoop, NSDate
from lxml import etree
import Quartz as CG
from selenium.common.exceptions import StaleElementReferenceException, WebDriverException
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.remote.command import Command

from .driver import wait
from .preferences import appkit_preferences


def preflight():
    if not AX.AXIsProcessTrusted():
        raise PermissionError("The test runner needs macOS Accessibility permission")
    if not CG.CGPreflightPostEventAccess():
        raise PermissionError("The test runner needs permission to post native events")
    if not CG.CGPreflightScreenCaptureAccess():
        raise PermissionError("The test runner needs macOS Screen Recording permission")


def pump():
    # NSWorkspace refreshes its running-app and activation snapshots on the
    # main event loop. Polling its properties alone leaves a frozen snapshot.
    NSRunLoop.currentRunLoop().runUntilDate_(NSDate.dateWithTimeIntervalSinceNow_(.001))


def private_applications(app):
    pump()
    path = app.resolve()
    matches = {}
    for item in NSWorkspace.sharedWorkspace().runningApplications():
        bundle = item.bundleURL()
        if (bundle is not None and bundle.lastPathComponent() == path.name
                and Path(bundle.path()).resolve() == path and not item.isTerminated()):
            matches[item.processIdentifier()] = item
    return matches


def running(app):
    return set(private_applications(app))


def attr(node, key):
    error, value = AX.AXUIElementCopyAttributeValue(node, key, None)
    if error in (AX.kAXErrorInvalidUIElement, AX.kAXErrorCannotComplete):
        raise StaleElementReferenceException(f"Native element disappeared reading {key}")
    return value if error == 0 else None


def decoded(value, kind):
    if value is not None and CF.CFGetTypeID(value) == AX.AXValueGetTypeID():
        ok, result = AX.AXValueGetValue(value, kind, None)
        if ok:
            return result
    return None


def rectangle(position, size):
    point = decoded(position, AX.kAXValueCGPointType)
    dims = decoded(size, AX.kAXValueCGSizeType)
    if point is None or dims is None:
        return dict(x=0, y=0, width=0, height=0)
    return dict(x=point.x, y=point.y, width=dims.width, height=dims.height)


def displays():
    status, ids, count = CG.CGGetActiveDisplayList(32, None, None)
    assert status == 0 and count
    result = {}
    for number in ids:
        frame = CG.CGDisplayBounds(number)
        result[number] = dict(id=number, rect=dict(x=frame.origin.x, y=frame.origin.y,
                                                 width=frame.size.width, height=frame.size.height))
    return result


def screenshot(rect=None):
    if rect is None:
        rect = displays()[CG.CGMainDisplayID()]["rect"]
    image = CG.CGWindowListCreateImage(
        CG.CGRectMake(rect["x"], rect["y"], rect["width"], rect["height"]),
        CG.kCGWindowListOptionOnScreenOnly, CG.kCGNullWindowID, CG.kCGWindowImageBestResolution)
    assert image is not None and CG.CGImageGetWidth(image), "WindowServer capture failed"
    buffer = CF.CFDataCreateMutable(None, 0)
    encoder = CG.CGImageDestinationCreateWithData(buffer, "public.png", 1, None)
    CG.CGImageDestinationAddImage(encoder, image, None)
    assert CG.CGImageDestinationFinalize(encoder)
    return bytes(buffer)


class Element:
    def __init__(self, handle, role, data, viewport=None, popover=False):
        self.handle = handle
        self.data = data
        self.viewport = viewport
        self.role = role
        self.popover = popover

    @property
    def rect(self):
        bounds = rectangle(attr(self.handle, "AXPosition"), attr(self.handle, "AXSize"))
        if self.viewport is not None:
            # AppKit reports the full document bounds for a scrollable text
            # view. Its midpoint can be tens of thousands of points offscreen.
            viewport = self.viewport.rect
            for origin, size in (("x", "width"), ("y", "height")):
                end = min(bounds[origin] + bounds[size], viewport[origin] + viewport[size])
                bounds[origin] = max(bounds[origin], viewport[origin])
                bounds[size] = max(0, end - bounds[origin])
        return bounds

    def dismissed(self):
        # A parent sheet may have an identically labelled button. Observe
        # the exact clicked element rather than looking up its title again.
        status, _ = AX.AXUIElementCopyAttributeValue(self.handle, "AXRole", None)
        return status == AX.kAXErrorInvalidUIElement or (status == 0 and not self.rect["width"])

    def is_displayed(self):
        return float(self.data["width"]) > 0 and float(self.data["height"]) > 0

    def is_enabled(self):
        return self.data.get("enabled") != "0"

    def get_attribute(self, key):
        if key == "value":
            value = attr(self.handle, "AXValue")
            if value is None:
                return ""
            return str(int(value)) if isinstance(value, bool) else str(value)
        return self.data.get(key)

    @property
    def screenshot_as_png(self):
        return screenshot(self.rect)


NAMES = {"AXDescription": "label", "AXTitle": "title", "AXIdentifier": "identifier",
         "AXValue": "value", "AXPlaceholderValue": "placeholderValue", "AXHelp": "help"}
ATTRIBUTES = ["AXRole", "AXChildren", "AXPosition", "AXSize", "AXEnabled", *NAMES]


def snapshot(root, *, visible_rows=False):
    """Read each element in one IPC round trip. References live for one lookup."""
    tree = etree.Element("AXApplication")
    elements = {}

    def visit(handle, parent, depth):
        if depth > 64:
            raise RuntimeError("Cyclic accessibility hierarchy")
        status, values = AX.AXUIElementCopyMultipleAttributeValues(handle, ATTRIBUTES, 0, None)
        # A detached SwiftUI child can return illegalArgument for a bulk
        # attribute read. Rebuild the entire snapshot within the read deadline.
        if status in (AX.kAXErrorInvalidUIElement, AX.kAXErrorCannotComplete, AX.kAXErrorIllegalArgument):
            raise StaleElementReferenceException(f"The accessibility tree changed ({status})")
        if status:
            raise RuntimeError(f"AXUIElementCopyMultipleAttributeValues failed: {status}")
        role, children, position, size, enabled, *labels = values
        # The menu bar contains commands even when no menu is open.
        if role in ("AXMenuBar", "AXTouchBar") or not isinstance(role, str):
            return
        data = {key: str(value) for key, value in rectangle(position, size).items()}
        if isinstance(enabled, (int, bool)):
            data["enabled"] = str(int(enabled))
        for key, value in zip(NAMES.values(), labels, strict=True):
            if isinstance(value, (str, int, float)):
                text = str(int(value)) if isinstance(value, bool) else str(value)
                data[key] = "".join(c for c in text if ord(c) >= 32 or c in "\t\r\n")
        item = etree.SubElement(parent, role, data)
        viewport = elements[parent] if role == "AXTextArea" and parent.tag == "AXScrollArea" else None
        popover = role == "AXButton" and next(item.iterancestors("AXPopover"), None) is not None
        elements[item] = Element(handle, role, data, viewport, popover)
        if visible_rows and role in ("AXOutline", "AXTable"):
            # AppKit can recycle offscreen cells while we traverse AXChildren.
            rows = attr(handle, "AXVisibleRows")
            if rows is not None:
                children = rows
        if CF.CFGetTypeID(children) == CF.CFArrayGetTypeID():
            for child in children:
                visit(child, item, depth + 1)

    for child in attr(root, "AXChildren") or []:
        visit(child, tree, 0)
    return tree, elements


MODIFIERS = {
    Keys.SHIFT: (56, CG.kCGEventFlagMaskShift), Keys.CONTROL: (59, CG.kCGEventFlagMaskControl),
    Keys.ALT: (58, CG.kCGEventFlagMaskAlternate), Keys.COMMAND: (55, CG.kCGEventFlagMaskCommand),
}
SPECIAL = {Keys.ENTER: 36, Keys.RETURN: 36, Keys.TAB: 48, Keys.ESCAPE: 53,
           Keys.BACKSPACE: 51, Keys.DELETE: 117, Keys.LEFT: 123, Keys.RIGHT: 124,
           Keys.DOWN: 125, Keys.UP: 126, Keys.HOME: 115, Keys.END: 119,
           Keys.PAGE_UP: 116, Keys.PAGE_DOWN: 121, Keys.F6: 97, "\r": 36, "\n": 36, "\t": 48}


class Lookup:
    def __init__(self, tree, elements):
        self.tree, self.elements = tree, elements

    def find_elements(self, by, query):
        assert by == "xpath"
        return [self.elements[item] for item in self.tree.xpath(query) if item in self.elements]


def unicode_batches(text):
    """Keep scalar boundaries within each 16-unit UTF-16 keyboard event."""
    start = units = 0
    for index, char in enumerate(text):
        size = 2 if ord(char) > 0xffff else 1
        if units + size > 16:
            yield text[start:index], units
            start, units = index, 0
        units += size
    if units:
        yield text[start:], units


class Session:
    displays = staticmethod(displays)

    def lookup(self):
        return Lookup(*self.read())

    def __init__(self, desktop):
        self.desktop = desktop
        self.pid = None
        self.child = None
        self.process = None
        self.source = CG.CGEventSourceCreate(CG.kCGEventSourceStatePrivate)

    def launch(self, directory):
        app = self.desktop.app
        assert app.resolve().is_relative_to(self.desktop.profile.root.resolve())
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        executable = app / "Contents/MacOS" / info["CFBundleExecutable"]
        with (self.desktop.profile.root / "app.log").open("ab") as log:
            self.child = subprocess.Popen(
                [executable, "--directory", str(directory), *appkit_preferences(self.desktop)],
                env=self.desktop.profile.env, stdout=log, stderr=subprocess.STDOUT,
            )
        self.pid = self.child.pid

        def registered():
            if self.child.poll() is not None:
                raise RuntimeError(f"Application exited during launch ({self.child.returncode})")
            process = private_applications(app).get(self.pid)
            return process if process is not None and process.isFinishedLaunching() else None

        self._bind(wait(registered, f"private app {self.pid} to finish launching"))
        wait(self.main_window, "main AppKit window")
        self.activate()

    def attach(self, pid):
        process = private_applications(self.desktop.app).get(pid)
        assert process is not None, "Only an observed private process may be attached"
        self._bind(process)

    def _bind(self, process):
        # Keep the verified NSRunningApplication for the lifetime of this
        # attachment. A fresh PID lookup can disappear during keyboard input.
        self.process = process
        self.pid = process.processIdentifier()
        self.root = AX.AXUIElementCreateApplication(self.pid)
        AX.AXUIElementSetMessagingTimeout(self.root, 3)

    def application(self):
        pump()
        if self.process is None or self.process.isTerminated():
            raise WebDriverException("application under test is not running")
        return self.process

    def allow_runner_network_consent(self):
        """Accept only the hosted runner's own local-network notification."""
        assert os.environ.get("GITHUB_ACTIONS") == "true"
        for process in NSRunningApplication.runningApplicationsWithBundleIdentifier_(
                "com.apple.UserNotificationCenter"):
            root = AX.AXUIElementCreateApplication(process.processIdentifier())
            tree, elements = snapshot(root)
            for window in tree.iter("AXWindow"):
                source = etree.tostring(window, encoding="unicode")
                if "hosted-compute-" not in source or "local networks" not in source:
                    continue
                [button] = window.xpath('.//AXButton[@title="Allow" or @label="Allow"]')
                target = elements[button]
                assert target.is_enabled() and target.is_displayed()
                path = self.desktop.profile.root / "runner-network-consent.xml"
                path.write_text(source)
                self.save_screenshot(path.with_suffix(".png"))
                assert AX.AXUIElementPerformAction(target.handle, "AXPress") == 0
                self.desktop.observations.append({"action": "allow_runner_local_network_consent"})
                self.activate()
                return

    def wait_for_field(self, field):
        def focused():
            current = attr(self.root, "AXFocusedUIElement")
            while current is not None and attr(current, "AXRole") in ("AXTextField", "AXComboBox"):
                if CF.CFEqual(current, field.handle):
                    return True
                current = attr(current, "AXParent")
            return False

        wait(focused, "keyboard focus in the clicked text field")

    def wait_for_text_area(self, name):
        # A row selection can briefly leave focus on the previous workspace's
        # terminal. Observe the same native text view on consecutive polls.
        previous = None

        def focused():
            nonlocal previous
            current = attr(self.root, "AXFocusedUIElement")
            if (current is None or attr(current, "AXRole") != "AXTextArea"
                    or attr(current, "AXDescription") != name):
                previous = None
                return False
            stable = previous is not None and CF.CFEqual(previous, current)
            previous = current
            return stable

        wait(focused, f"keyboard focus in {name}")

    def target_ready(self, item, bounds):
        # A menu or moving sidebar can expose its final accessibility
        # frame before WindowServer places the button under that point.
        if item.role != "AXButton":
            return True
        x, y = bounds["x"] + bounds["width"]/2, bounds["y"] + bounds["height"]/2
        # The accessibility frame jumps to its destination at the start of
        # a SwiftUI animation. The visible control can still be moving. Wait
        # for matching pixels, including the end of a popover's fade-in.
        patch = dict(x=x-12, y=y-12, width=24, height=24)
        pixels = screenshot(patch)
        for _ in range(3 if item.popover else 1):
            time.sleep(.075)
            if screenshot(patch) != pixels or item.rect != bounds:
                return False
        status, hit = AX.AXUIElementCopyElementAtPosition(self.root, x, y, None)
        if status:
            return False
        # AppKit can expose the hosting group for a SwiftUI toolbar button.
        # Only accept the button's own group, never another toolbar item.
        if hit is not None and attr(hit, "AXRole") == "AXGroup":
            parent = attr(item.handle, "AXParent")
            if parent is not None and CF.CFEqual(hit, parent):
                return item.rect == bounds
        while hit is not None and attr(hit, "AXRole") not in ("AXApplication", "AXWindow"):
            if CF.CFEqual(hit, item.handle):
                return item.rect == bounds
            hit = attr(hit, "AXParent")
        return False

    def check_front(self):
        expected = self.desktop.dialog_pid if self.desktop.dialog_active else self.pid

        def foreground():
            pump()
            current = NSWorkspace.sharedWorkspace().frontmostApplication()
            return current is not None and current.processIdentifier() == expected

        # A window transition can briefly leave no frontmost application.
        # Never raise another window or dispatch input while waiting.
        wait(foreground, f"native input focus for {expected}", timeout=2)

    def activate(self):
        app = self.application()
        app.activateWithOptions_(NSApplicationActivateIgnoringOtherApps)
        wait(lambda: pump() or app.isActive(), "owned application is active")
        self.check_front()

    def window_handle(self):
        self.application()
        main = attr(self.root, "AXMainWindow")
        if main is None:
            windows = attr(self.root, "AXWindows") or []
            if len(windows) == 1:
                main = windows[0]
        return main

    def position_window(self, x, y):
        # A title-bar drag can snap to a tile or another window on the desktop.
        window = wait(self.window_handle, "main AppKit window")
        value = AX.AXValueCreate(AX.kAXValueCGPointType, CG.CGPointMake(x, y))
        status = AX.AXUIElementSetAttributeValue(window, "AXPosition", value)
        assert status == 0, f"Could not position the native window: {status}"

    def size_window(self, width, height):
        window = wait(self.window_handle, "main AppKit window")
        value = AX.AXValueCreate(AX.kAXValueCGSizeType, CG.CGSizeMake(width, height))
        status = AX.AXUIElementSetAttributeValue(window, "AXSize", value)
        assert status == 0, f"Could not resize the native window: {status}"

    def main_window(self):
        main = self.window_handle()
        if main is not None:
            return rectangle(attr(main, "AXPosition"), attr(main, "AXSize"))

    def quit(self, *, cleanup_installation=False):
        if self.pid in running(self.desktop.app):
            app = self.application()
            if cleanup_installation:
                # A modal sheet can defer AppKit's Quit command indefinitely.
                # Only fixture teardown ends its owned process directly. A
                # relaunch within a scenario must still use ordinary AppKit quit.
                assert self.desktop.app.resolve().is_relative_to(self.desktop.profile.root.resolve())
                if not app.isTerminated():
                    try:
                        os.kill(self.pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
            else:
                assert app.terminate(), "AppKit rejected native termination"
            try:
                wait(lambda: self.pid not in running(self.desktop.app), "owned client terminates", timeout=5)
            except AssertionError:
                if self.pid in running(self.desktop.app):
                    self.application().forceTerminate()
                raise
        if self.child is not None:
            try:
                self.child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.child.terminate()
                self.child.wait(timeout=5)
                raise

    def read(self, *, visible_rows=False):
        self.application()
        return snapshot(self.root, visible_rows=visible_rows)

    @property
    def page_source(self):
        return etree.tostring(self.read()[0], encoding="unicode")

    def get_screenshot_as_png(self):
        return screenshot()

    def save_screenshot(self, path):
        return bool(Path(path).write_bytes(screenshot()))

    def shell_command(self, text):
        # Keep the source alive through the following Return key. A separate
        # helper can exit with its final Unicode event still in flight.
        assert not self.desktop.dialog_active and CG.CGPreflightPostEventAccess()
        app = self.application()
        assert Path(app.bundleURL().path()).resolve() == self.desktop.app.resolve()
        # An unattached input client observes the layout without changing it.
        client = NSTextView.alloc().initWithFrame_(((0, 0), (1, 1)))
        context = client.inputContext()
        layout = context.selectedKeyboardInputSource()
        assert layout and self.source is not None
        count = 0
        for batch, units in unicode_batches(text):
            for down in (True, False):
                self.check_front()
                assert app.isActive() and context.selectedKeyboardInputSource() == layout
                event = CG.CGEventCreateKeyboardEvent(self.source, 0, down)
                CG.CGEventSetFlags(event, 0)
                CG.CGEventKeyboardSetUnicodeString(event, units, batch)
                CG.CGEventPost(CG.kCGHIDEventTap, event)
                count += 1
                # Let the input server release the repeated virtual key.
                time.sleep(.005)
        assert context.selectedKeyboardInputSource() == layout
        return {"pid": self.pid, "source": layout, "text": text, "key_events": count,
                "backend": "CGEvent Unicode key down/up"}

    def keys(self, actions):
        flags = 0
        self.check_front()
        for item in actions:
            if item["type"] == "pause":
                continue
            key = item["value"]
            down = item["type"] == "keyDown"
            extra = 0
            if key in MODIFIERS:
                code, flag = MODIFIERS[key]
                flags = flags | flag if down else flags & ~flag
            elif key in SPECIAL:
                code = SPECIAL[key]
            else:
                mapped = self.desktop.layout_keys[key]
                code = mapped["key_code"]
                if mapped["shift"]:
                    extra |= CG.kCGEventFlagMaskShift
                if mapped["option"]:
                    extra |= CG.kCGEventFlagMaskAlternate
            event = CG.CGEventCreateKeyboardEvent(self.source, code, down)
            CG.CGEventSetFlags(event, flags | extra)
            CG.CGEventPost(CG.kCGHIDEventTap, event)
        assert not flags, "Native key stream must release modifiers"

    def execute(self, command, params):
        # The shared keyboard builder emits a single W3C event stream.
        assert command == Command.W3C_ACTIONS
        [source] = params["actions"]
        assert source["type"] == "key"
        self.keys(source["actions"])

    def mouse(self, kind, x, y, button=0, flags=0):
        self.check_front()
        event = CG.CGEventCreateMouseEvent(self.source, kind, (x, y), button)
        CG.CGEventSetFlags(event, flags)
        CG.CGEventSetIntegerValueField(event, CG.kCGMouseEventClickState, 1)
        CG.CGEventPost(CG.kCGHIDEventTap, event)

    def hover(self, x, y):
        self.mouse(CG.kCGEventMouseMoved, x, y)

    def click(self, x, y, button=0, control=False):
        native, down, up = {
            0: (CG.kCGMouseButtonLeft, CG.kCGEventLeftMouseDown, CG.kCGEventLeftMouseUp),
            1: (CG.kCGMouseButtonCenter, CG.kCGEventOtherMouseDown, CG.kCGEventOtherMouseUp),
            2: (CG.kCGMouseButtonRight, CG.kCGEventRightMouseDown, CG.kCGEventRightMouseUp),
        }[button]
        flags = CG.kCGEventFlagMaskControl if control else 0
        self.mouse(CG.kCGEventMouseMoved, x, y)
        self.mouse(down, x, y, native, flags)
        self.mouse(up, x, y, native, flags)

    def drag(self, start_x, start_y, end_x, end_y, hold=0.1):
        self.mouse(CG.kCGEventMouseMoved, start_x, start_y)
        # Allow WindowServer to update the cursor's edge hit area after an
        # AXPosition change before starting a physical drag.
        time.sleep(.06)
        self.mouse(CG.kCGEventLeftMouseDown, start_x, start_y)
        # AppKit anchors an edge resize at the first event that moves the
        # pointer. Approach the edge in one-point increments before sweeping
        # across the screen so the anchor is independent of gesture length.
        dx, dy = end_x - start_x, end_y - start_y
        distance = max(abs(dx), abs(dy), 1)
        for step in (1, 2, 3):
            fraction = min(step / distance, 1)
            self.mouse(CG.kCGEventLeftMouseDragged, start_x + dx * fraction, start_y + dy * fraction)
            time.sleep(.025)
        start = min(3 / distance, 1)
        for step in range(1, 21):
            fraction = start + (1 - start) * step / 20
            self.mouse(CG.kCGEventLeftMouseDragged, start_x + dx * fraction, start_y + dy * fraction)
            time.sleep(.012)
        time.sleep(hold)
        self.mouse(CG.kCGEventLeftMouseUp, end_x, end_y)

    def scroll(self, x, y, dy):
        self.mouse(CG.kCGEventMouseMoved, x, y)
        event = CG.CGEventCreateScrollWheelEvent(self.source, CG.kCGScrollEventUnitPixel, 1, round(dy))
        CG.CGEventPost(CG.kCGHIDEventTap, event)
