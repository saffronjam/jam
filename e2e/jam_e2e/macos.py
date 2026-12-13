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
from AppKit import NSRunningApplication, NSApplicationActivateIgnoringOtherApps, NSWorkspace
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


def running(app):
    pump()
    path = app.resolve()
    return {item.processIdentifier() for item in NSWorkspace.sharedWorkspace().runningApplications()
            if item.bundleURL() is not None and item.bundleURL().lastPathComponent() == path.name
            and Path(item.bundleURL().path()).resolve() == path
            and not item.isTerminated()}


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
    def __init__(self, handle, data):
        self.handle = handle
        self.data = data

    @property
    def rect(self):
        return rectangle(attr(self.handle, "AXPosition"), attr(self.handle, "AXSize"))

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


def snapshot(root):
    """Read each element in one IPC round trip. References live for one lookup."""
    tree = etree.Element("AXApplication")
    elements = {}

    def visit(handle, parent, depth):
        if depth > 64:
            raise RuntimeError("Cyclic accessibility hierarchy")
        status, values = AX.AXUIElementCopyMultipleAttributeValues(handle, ATTRIBUTES, 0, None)
        if status in (AX.kAXErrorInvalidUIElement, AX.kAXErrorCannotComplete):
            raise StaleElementReferenceException("The accessibility tree changed")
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
        elements[item] = Element(handle, data)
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


class Session:
    displays = staticmethod(displays)

    def lookup(self):
        return Lookup(*self.read())

    def __init__(self, desktop):
        self.desktop = desktop
        self.pid = None
        self.child = None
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
            return self.pid in running(app)

        wait(registered, "application registered with Launch Services")
        self.attach(self.pid)
        self.activate()
        wait(self.main_window, "main AppKit window")

    def attach(self, pid):
        assert pid in running(self.desktop.app), "Only an observed private process may be attached"
        self.pid = pid
        self.root = AX.AXUIElementCreateApplication(pid)
        AX.AXUIElementSetMessagingTimeout(self.root, 3)

    def application(self):
        app = NSRunningApplication.runningApplicationWithProcessIdentifier_(self.pid)
        if app is None or app.isTerminated() or app.bundleURL() is None or (
                Path(app.bundleURL().path()).resolve() != self.desktop.app.resolve()):
            raise WebDriverException("application under test is not running")
        return app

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

    def check_front(self):
        pump()
        expected = self.desktop.dialog_pid if self.desktop.dialog_active else self.pid
        current = NSWorkspace.sharedWorkspace().frontmostApplication()
        assert current and current.processIdentifier() == expected, f"Native input lost focus for {expected}"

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
        # Positioning prepares the edge for a physical resize. A title-bar
        # drag here can snap to a tile or another window on the desktop.
        window = wait(self.window_handle, "main AppKit window")
        value = AX.AXValueCreate(AX.kAXValueCGPointType, CG.CGPointMake(x, y))
        status = AX.AXUIElementSetAttributeValue(window, "AXPosition", value)
        assert status == 0, f"Could not position the native window: {status}"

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

    def read(self):
        self.application()
        return snapshot(self.root)

    @property
    def page_source(self):
        return etree.tostring(self.read()[0], encoding="unicode")

    def get_screenshot_as_png(self):
        return screenshot()

    def save_screenshot(self, path):
        return bool(Path(path).write_bytes(screenshot()))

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
