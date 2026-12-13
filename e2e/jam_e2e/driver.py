"""Native drivers share WebDriver operations, not product decision logic."""

import json
import os
import plistlib
import shlex
import signal
import socket
import subprocess
import time
from itertools import groupby
from pathlib import Path
from xml.etree import ElementTree

from appium import webdriver
from appium.options.common import AppiumOptions
from appium.webdriver.client_config import AppiumClientConfig
from selenium.common.exceptions import (
    InvalidElementStateException,
    NoSuchElementException,
    StaleElementReferenceException,
    WebDriverException,
)
from selenium.webdriver.common.actions.action_builder import ActionBuilder
from selenium.webdriver.common.actions.key_input import KeyInput
from selenium.webdriver.common.actions.pointer_input import PointerInput
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys


def literal(text, platform="linux"):
    if platform == "macos":
        # Foundation's XPath parser resolves XML entity references inside literals.
        text = text.replace("&", "&amp;")
    if "'" not in text:
        return "'" + text + "'"
    if '"' not in text:
        return '"' + text + '"'
    return "concat(" + ', "\'", '.join("'" + part + "'" for part in text.split("'")) + ")"


def wait(check, description, timeout=20):
    deadline = time.monotonic() + timeout
    while True:
        try:
            value = check()
            if value:
                return value
        except (NoSuchElementException, StaleElementReferenceException):
            pass
        if time.monotonic() >= deadline:
            raise AssertionError(f"Timed out waiting for {description}")
        time.sleep(0.1)


class Desktop:
    def __init__(self, platform, endpoint, app, profile):
        self.platform, self.endpoint, self.app, self.profile = platform, endpoint, app, profile
        self.session = None
        self.saved_clipboard = None
        self.saved_binary_clipboard = None
        self.clipboard_owner = self
        self.dialog_active = False
        self.linux_primary_session = None
        self.attached_linux_pid = None
        self.composition = None
        self.observations = []
        self.input_sources = []
        self.layout_keys = {}
        self.native_input_method = None
        self.capture_scale = 1
        self.display_origin = None
        self.display_scale_state = None
        self.external_app = False
        self.wda_port = None
        self.observed_process = None

    def launch(self, directory=None, externally_owned=False, attach_existing=False, linux_pid=None):
        self.observed_process = None
        options = AppiumOptions()
        arguments = ["--directory", str(directory or self.profile.repo)]
        if self.platform == "macos":
            self.external_app = self.external_app or externally_owned
            if self.external_app:
                assert self.app.resolve().is_relative_to(self.profile.root.resolve()), \
                    "External application ownership requires its private installation"
            if attach_existing:
                assert self.external_app, "Automation reconnection must preserve the application"
            with (self.app / "Contents/Info.plist").open("rb") as info:
                bundle_id = plistlib.load(info)["CFBundleIdentifier"]
            caps = {
                "platformName": "mac",
                "appium:automationName": "mac2",
                "appium:appPath": str(self.app),
                "appium:bundleId": bundle_id,
                "appium:arguments": arguments,
                "appium:environment": self.profile.env,
                # Installer/rollback observations can take 90 seconds without
                # a WebDriver command. Keep the native session alive through it.
                "appium:newCommandTimeout": 180,
            }
            if self.external_app:
                caps["appium:skipAppKill"] = True
            if attach_existing:
                caps["appium:noReset"] = True
                # Start only the automation runner. Mac2 noReset with an app
                # path can launch a stopped app; explicit observed-PID binding
                # below must never repair a product crash by relaunching it.
                for key in ("appium:appPath", "appium:bundleId", "appium:arguments", "appium:environment"):
                    caps.pop(key)
            if self.wda_port is not None:
                caps["appium:systemPort"] = self.wda_port
        else:
            if not self.profile.env.get("KWIN_PID"):
                raise AssertionError(
                    "Linux acceptance requires the isolated KWin Wayland runner (KWIN_PID)"
                )
            caps = {
                "platformName": "linux",
                "appium:app": str(linux_pid) if linux_pid is not None else shlex.join([str(self.app), *arguments]),
                "appium:environ": dict(self.profile.env, GDK_BACKEND="wayland"),
                "timeouts": {"implicit": 15000},
            }
        options.load_capabilities(caps)
        config = AppiumClientConfig(
            remote_server_addr=self.endpoint,
            timeout=180,
            init_args_for_pool_manager={"init_args_for_pool_manager": {"retries": False}},
        )
        self.session = webdriver.Remote(self.endpoint, options=options, client_config=config)
        self.attached_linux_pid = linux_pid
        # Initial WDA compilation has its own larger budget. An unavailable
        # driver must not leave diagnostics and teardown waiting indefinitely.
        config.timeout = 30
        if self.platform == "linux":
            # The pinned KDE driver exposes the legacy timeout endpoint.
            self.session.command_executor.add_command(
                "atspiImplicitWait", "POST", "/session/$sessionId/timeouts/implicit_wait"
            )
            self.session.execute("atspiImplicitWait", {"ms": 100})
        else:
            self.session.implicitly_wait(0)
            self.session.update_settings({"fetchFullText": True})

    def quit(self, *, cleanup_installation=False):
        if self.linux_primary_session is not None:
            self.session.quit()
            self.session, self.linux_primary_session = self.linux_primary_session, None
        if (self.session is not None or (cleanup_installation and self.platform == "linux")
                or (self.platform == "macos" and (self.external_app or self.dialog_active))):
            failures = []
            if self.platform == "macos" and self.external_app and not self.dialog_active:
                try:
                    pids = self.application_pids()
                    assert len(pids) <= 1, "Normal quit requires one owned main process"
                    if pids:
                        helper = Path(__file__).parents[1] / "native/macos/terminate.swift"
                        subprocess.run(["/usr/bin/swift", str(helper), str(self.app), str(next(iter(pids)))],
                                       check=True, capture_output=True, text=True, timeout=30)
                        wait(lambda: not self.application_pids(), "normal owned native client quit")
                except Exception as error:
                    failures.append(error)
                    self.dialog_active = True  # Still clean all owned children after a failed normal quit.
            if self.platform == "macos" and self.dialog_active:
                # On a failed prompt case, snapshotting/terminating the
                # ambiguous XCTest app can itself hang. Clean up only apps
                # from this case's private copied installation before WDA.
                try:
                    from .processes import stop_process_tree

                    assert self.app.resolve().is_relative_to(self.profile.root.resolve())
                    remaining = stop_process_tree(self.application_pids())
                    wait(lambda: not self.application_pids(), "private prompt/client cleanup")
                    self.dialog_active = False
                    if remaining:
                        failures.append(AssertionError(f"Private prompt/client required forced cleanup: {remaining}"))
                except Exception as error:
                    failures.append(error)
            session, self.session = self.session, None
            try:
                if session is not None:
                    session.quit()
            except Exception as error:
                failures.append(error)
            if self.platform == "linux" and self.app.is_relative_to(self.profile.root):
                # WebDriver owns ordinary launches. A PID attachment leaves
                # the relaunched client running. Sibling clients share its path.
                owned = set()
                if cleanup_installation:
                    owned = self.application_pids()
                elif self.attached_linux_pid is not None:
                    owned.add(self.attached_linux_pid)
                for pid in owned:
                    try:
                        with os.fdopen(os.pidfd_open(pid), "rb", buffering=0) as handle:
                            if pid in self.application_pids():
                                signal.pidfd_send_signal(handle.fileno(), signal.SIGTERM)
                    except ProcessLookupError:
                        pass
                if owned:
                    wait(lambda: owned.isdisjoint(self.application_pids()), "owned Linux client quit")
                self.attached_linux_pid = None
            if failures:
                raise AssertionError("Native client cleanup failed: " + "; ".join(map(str, failures))) from failures[0]

    def application_pids(self):
        if self.platform == "macos":
            helper = Path(__file__).parents[1] / "native/macos/applications.swift"
            result = subprocess.run(
                ["/usr/bin/swift", str(helper), str(self.app)],
                check=True, capture_output=True, text=True, timeout=30,
            )
            return set(json.loads(result.stdout))
        result = set()
        for process in Path("/proc").iterdir():
            if not process.name.isdigit():
                continue
            try:
                if (process / "exe").resolve(strict=True) == self.app.resolve():
                    result.add(int(process.name))
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                continue
        return result

    def client_pid(self):
        if self.platform == "linux":
            return self.session.execute_script("linux: applicationPid", {})
        pids = self.application_pids()
        assert len(pids) == 1, f"Expected one process for {self.app}: {pids}"
        return next(iter(pids))

    def activate(self):
        if self.platform == "macos":
            if self.observed_process is None:
                self.session.execute_script("macos: activateApp", {"path": str(self.app)})
            self.activate_owned_client()
            self.activate_owned_client(inspect=True)
        else:
            self.session.execute_script("linux: activateWindow", {})

    def activate_owned_client(self, inspect=False):
        helper = Path(__file__).parents[1] / "native/macos/activate.swift"
        pid = self.client_pid()
        if self.observed_process is not None:
            assert pid == self.observed_process, "The explicitly observed native client changed"
        result = subprocess.run(["/usr/bin/swift", str(helper), str(self.app), str(pid),
                                 *(["--inspect"] if inspect else [])],
                                check=True, capture_output=True, text=True, timeout=30)
        observation = json.loads(result.stdout)
        self.observations.append({"action": "observe_owned_client" if inspect else "activate_owned_client",
                                  **observation})
        assert observation["foreground"] == pid and observation["active"], observation

    def input_source(self, name):
        self.activate()
        if self.platform == "macos":
            identifiers = {"French": "com.apple.keylayout.French", "German": "com.apple.keylayout.German",
                           "Japanese": "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese"}
            helper = Path(__file__).parents[1] / "native/macos/input-source.swift"
            before = self.native_input_command(["/usr/bin/swift", str(helper), identifiers[name], "--inspect"])
            self.input_sources.append(json.loads(before.stdout))
            result = self.native_input_command(["/usr/bin/swift", str(helper), identifiers[name]])
            observation = json.loads(result.stdout)
            self.native_input_method = observation["selected"] if name == "Japanese" else None
            self.read_layout_keys()
        elif name == "Japanese":
            before = self.ibus_engine()
            self.input_sources.append({"kind": "ibus", "before": before})
            self.ibus_engine("mozc-jp")
            selected = self.ibus_engine()
            assert selected == "mozc-jp", "The real Japanese input engine was not selected"
            observation = {"before": before, "selected": selected, "kind": "ibus"}
        else:
            request = {"layout": {"French": "fr", "German": "de"}[name]}
            self.input_sources.append(self.session.execute_script("linux: keyboardLayout", {
                **request, "inspect": True,
            }))
            observation = self.session.execute_script("linux: keyboardLayout", request)
        self.observations.append({"action": "input_source", **observation})

    def restore_input_source(self):
        while self.input_sources:
            previous = self.input_sources[-1]
            if self.platform == "macos":
                helper = Path(__file__).parents[1] / "native/macos/input-source.swift"
                command = ["/usr/bin/swift", str(helper), previous["before"]]
                command.extend(reversed(previous["restore_disable"]))
                result = self.native_input_command(command)
                observation = json.loads(result.stdout)
                selected = observation["selected"]
                self.native_input_method = selected if selected.startswith("com.apple.inputmethod.") else None
            elif previous.get("kind") == "ibus":
                self.ibus_engine(previous["before"])
                observation = {"selected": self.ibus_engine(), "kind": "ibus"}
            else:
                observation = self.session.execute_script("linux: keyboardLayout", {"layout": previous["before"]})
            assert observation["selected"] == previous["before"], observation
            self.observations.append({"action": "restore_input_source", **observation})
            self.input_sources.pop()
            if self.platform == "macos":
                self.read_layout_keys()

    def read_layout_keys(self):
        helper = Path(__file__).parents[1] / "native/macos/layout-keys.swift"
        result = self.native_input_command(["/usr/bin/swift", str(helper)])
        self.layout_keys = json.loads(result.stdout)
        self.observations.append({"action": "native_layout_keys", "keys": self.layout_keys})

    def native_input_command(self, command):
        result = subprocess.run(command, capture_output=True, text=True, timeout=30)
        with (self.profile.repo / "native-input-source.log").open("a") as log:
            log.write(json.dumps({"command": command, "returncode": result.returncode,
                                  "stdout": result.stdout, "stderr": result.stderr}) + "\n")
        try:
            result.check_returncode()
        except subprocess.CalledProcessError as error:
            error.add_note("Native input-source output:\n" + result.stdout + result.stderr)
            raise
        return result

    def ibus_engine(self, selected=None):
        assert self.profile.env.get("IBUS_ADDRESS") == "unix:path=" + str(self.profile.root / "ibus.sock"), \
            "Japanese input requires its owned IBus fixture"
        helper = Path(__file__).parents[1] / "fixtures/ibus_engine.py"
        result = subprocess.run(["/usr/bin/python3", str(helper), *([selected] if selected else [])],
                                env=self.profile.env, check=True, capture_output=True,
                                text=True, timeout=5)
        return json.loads(result.stdout)["selected"]

    def higher_display_scale(self, surface=("Terminal", "terminal", 0)):
        from .scaling import DisplayScale

        assert self.display_scale_state is None or self.display_scale_state.original is None
        self.display_scale_state = DisplayScale(self, surface)
        self.display_scale_state.start()

    def restore_display_scale(self):
        if self.display_scale_state is not None:
            self.display_scale_state.restore()

    def dialog(self, title):
        if self.platform == "macos":
            # OpenSSH's native prompt is another process from the same
            # bundle/path. XCTest snapshots hang on that ambiguous identity.
            # Observe its owned window pixels without asking XCTest to resolve
            # the ambiguous helper. The main PID is rebound after it exits.
            self.dialog_active = True
            window = self.dialog_window()
            self.dialog_pid = window["pid"]
            from .dialogs import screen_target

            screen_target(self, title, region=self._dialog_region)
            pids = self.application_pids()
            assert len(pids) == 2, f"Expected main client and its private native prompt: {pids}"
            self.dialog_primary = pids - {self.dialog_pid}
            assert len(self.dialog_primary) == 1
            self.observations.append({"action": "native_dialog", "title": title,
                                      "pids": sorted(pids)})
        else:
            if self.linux_primary_session is None:
                self.dialog_primary = {self.client_pid()}
            else:
                self.session.quit()
                self.session, self.linux_primary_session = self.linux_primary_session, None

            def prompt_process():
                helpers = self.application_pids() - self.dialog_primary
                assert len(helpers) <= 1, f"Multiple SSH prompts in the private installation: {helpers}"
                return next(iter(helpers), None)

            self.dialog_pid = wait(prompt_process, "OpenSSH starts its native prompt", timeout=45)
            # The KDE driver accepts a PID to attach to an existing accessible
            # application. Closing that automation session leaves the process alone.
            options = AppiumOptions().load_capabilities({
                "platformName": "linux", "appium:app": str(self.dialog_pid),
                "timeouts": {"implicit": 10000},
            })
            prompt = webdriver.Remote(self.endpoint, options=options)
            self.linux_primary_session, self.session = self.session, prompt
            assert self.client_pid() == self.dialog_pid
            self.expect(title)

    def dialog_window(self):
        helper = Path(__file__).parents[1] / "native/macos/dialog-window.swift"

        def visible():
            result = subprocess.run(["/usr/bin/swift", str(helper), str(self.app)],
                                    check=True, capture_output=True, text=True, timeout=30)
            windows = json.loads(result.stdout)
            assert len(windows) <= 1, f"Ambiguous owned native prompt windows: {windows}"
            return windows[0] if windows else False

        window = wait(visible, "OS-owned native prompt window")
        self.observations.append({"action": "dialog_window", **window})
        return window

    def _dialog_region(self):
        window = self.dialog_window()
        assert window["pid"] == self.dialog_pid, "The prompt changed while observing its controls"
        return window["rect"]

    def dialog_button(self, title):
        if self.platform == "macos":
            assert self.dialog_active, "No native dialog is being observed"
            # Return cancels host trust but submits a password. Click the
            # requested button in the observed helper, just as a user would.
            from .dialogs import prompt_button_bounds

            bounds = prompt_button_bounds(self, title)
            self._click_bounds(self._actions(desktop=True), bounds)
            self.observations.append({"action": "native_dialog_click", "title": title,
                                      "bounds": bounds, "pid": self.dialog_pid})
            wait(lambda: self.dialog_pid not in self.application_pids(), "acted-on native prompt exits")
        else:
            assert self.client_pid() == self.dialog_pid
            self.click(title, "button")
            wait(lambda: self.dialog_pid not in self.application_pids(), "acted-on SSH prompt exits")

    def finish_dialogs(self):
        if self.platform == "linux" and self.linux_primary_session is not None:
            self.session.quit()
            self.session, self.linux_primary_session = self.linux_primary_session, None
            wait(lambda: self.application_pids() == self.dialog_primary, "SSH prompt closes")
            assert {self.client_pid()} == self.dialog_primary
        if self.platform == "macos":
            wait(lambda: self.application_pids() == self.dialog_primary,
                 "authentication completes with the original client")
            # XCTest retains the helper in its process-wide application cache,
            # even after setProcessID changes the object's reported PID. Start
            # a fresh automation runner, preserving the actual main process.
            assert self.external_app, "Native prompt cases must own app lifetime outside XCTest"
            self.activate_owned_client()
            previous_port = self.wda_port
            previous, self.session = self.session, None
            previous.quit()  # skipAppKill avoids touching the stale XCTest app.
            assert self.application_pids() == self.dialog_primary, "Automation disconnected the client"
            with socket.socket() as available:
                available.bind(("127.0.0.1", 0))
                self.wda_port = available.getsockname()[1]
            # The pinned driver's changed systemPort starts a fresh WDA/XCTest
            # process. An app-less session cannot relaunch the product.
            self.launch(attach_existing=True)
            assert self.application_pids() == self.dialog_primary, "Automation changed the client"
            self.attach_process(next(iter(self.dialog_primary)))
            self.observations.append({"action": "reconnect_native_automation",
                                      "before_port": previous_port, "port": self.wda_port,
                                      "pids": sorted(self.dialog_primary)})
            self.dialog_active = False

    def attach_process(self, pid):
        assert self.app.resolve().is_relative_to(self.profile.root.resolve()), \
            "Explicit process ownership requires the case's private installation"
        assert pid in self.application_pids(), "Native attachment requires an observed owned process"
        self.session.execute_script("macos: launchApp", {
            "path": str(self.app), "environment": {"webdriver:attachProcess": pid},
        })
        assert pid in self.application_pids(), "Automation changed the observed native process"
        self.observed_process = pid
        # XCTest can later clear its PID and skip termination on session quit.
        # Own normal shutdown through NSRunningApplication for this private app.
        self.external_app = True
        self.observations.append({"action": "attach_process", "pid": pid})

    def select_word(self, text):
        from .dialogs import screen_target

        rectangle = screen_target(self, text, prefix="selection", bounds=True, terminal=True)
        # Select the printed glyphs with the terminal's ordinary drag gesture.
        # Inset the endpoints so neither lands in a neighbouring cell.
        inset = min(2, rectangle["width"] / (len(text) * 2))
        start = rectangle["x"] + inset
        end = rectangle["x"] + rectangle["width"] - inset
        y = rectangle["y"] + rectangle["height"] / 2
        if self.platform == "macos":
            self.session.execute_script("macos: clickAndDragAndHold", {
                "startX": start, "startY": y, "endX": end, "endY": y,
                "duration": 0.5, "holdDuration": 0.2,
            })
        else:
            actions = ActionBuilder(self.session)
            actions.pointer_action.move_to_location(round(start), round(y))
            actions.pointer_action.pointer_down().pause(0.2)
            actions.pointer_action.move_to_location(round(end), round(y)).pointer_up()
            actions.perform()

    def copy(self):
        self.chord("cmd+c" if self.platform == "macos" else "ctrl+shift+c")

    def choose_directory(self, path):
        self.fill("Folder path", str(path))
        self.click("Open Workspace", "button")

    def _actions(self, desktop=False, duration=250):
        if (self.platform == "macos" and (desktop or self.observed_process is not None)
                and not self.dialog_active):
            self.activate_owned_client(inspect=True)
        if self.platform == "macos" and (desktop or self.dialog_active or self.observed_process is not None):
            return ActionBuilder(self.session, duration=duration,
                                 mouse=PointerInput("mouse", "desktop-pointer"),
                                 keyboard=KeyInput("desktop-keyboard"))
        return ActionBuilder(self.session, duration=duration)

    def follow_restart(self, previous):
        def restarted():
            current = self.application_pids()
            return current if len(current) == 1 and not current & previous else False

        current = wait(restarted, "updater automatically relaunches the private application", timeout=90)
        if self.platform == "macos":
            # Construct a fresh XCTest application object after the updater's
            # relaunch. Its old object still tracks the terminated PID.
            # Observe the replacement first, so launchApp cannot conceal a
            # missing automatic relaunch by creating one for the product.
            self.session.execute_script("macos: launchApp", {"path": str(self.app)})
        else:
            assert self.app.is_relative_to(self.profile.root), "Expected a private Linux installation"
            self.session.quit()
            self.session = None
            self.launch(linux_pid=next(iter(current)))
            assert self.client_pid() in current
        assert self.application_pids() == current, "Automation changed the restarted process"
        self.observations.append({"action": "follow_restart", "previous": sorted(previous),
                                  "current": sorted(current)})

    def _read_accessibles(self, read):
        deadline = time.monotonic() + 3
        while True:
            try:
                return read()
            except WebDriverException as error:
                message = str(error)
                gone = "/a11y/" in message and (
                    "atspi_error: Object does not exist at path" in message or
                    ("atspi_error: No such interface" in message and "org.a11y.atspi.Accessible" in message)
                )
                # KDE resolves an XPath match by child index after sampling the
                # tree. Retiring a tab in between invalidates that path as well.
                removed_child = ("in locator" in message and "in Accessible_getitem" in message
                                 and "IndexError" in message)
                if self.platform != "linux" or not (gone or removed_child) or time.monotonic() >= deadline:
                    raise
                # Source and XPath both walk a live tree. Read its replacement
                # before returning a target for any subsequent input.
                time.sleep(.05)

    def tree(self):
        return self._read_accessibles(lambda: self.session.page_source)

    def texts(self):
        return self._read_accessibles(self._visible_texts)

    def _visible_texts(self):
        root = ElementTree.fromstring(self.session.page_source)
        values = []
        touchbar = {node for bar in root.iter("XCUIElementTypeTouchBar") for node in bar.iter()}
        for node in root.iter():
            if node in touchbar:
                continue
            attributes = node.attrib
            if self.platform == "macos":
                if (
                    float(attributes.get("width", 0)) <= 0
                    or float(attributes.get("height", 0)) <= 0
                ):
                    continue
            elif "showing" not in attributes.get("states", "").lower():
                continue
            values.append(
                " ".join(
                    attributes.get(key, "")
                    for key in ("name", "label", "title", "value", "description", "text")
                )
            )
        if self.platform == "linux":
            # KDE's XML snapshot omits the AT-SPI Text interface contents.
            # Read visible text widgets through the driver's standard API.
            roles = "//text | //entry"
            if root.find(".//document_web") is not None:
                roles += " | //document_web//table_cell | //document_web//column_header | //document_web//paragraph"
            for element in self.session.find_elements(By.XPATH, roles):
                if element.is_displayed():
                    values.append(self._live_text(element))
        else:
            # XCTest's ordinary snapshots truncate text values at 512
            # characters. Mac2's full-text setting applies to element.text.
            for element in self.session.find_elements(By.CLASS_NAME, "XCUIElementTypeTextView"):
                if element.is_displayed():
                    values.append(self._live_text(element))
            if any(len(node.attrib.get("value", "")) >= 512
                   for node in root.iter("XCUIElementTypeStaticText")):
                # Apple's XPath rejects some long text predicates. Enumerate
                # native text elements rather than embedding their contents.
                for element in self.session.find_elements(By.CLASS_NAME, "XCUIElementTypeStaticText"):
                    if element.is_displayed() and len(element.get_attribute("value") or "") >= 512:
                        values.append(self._live_text(element))
        return "\n".join(values)

    def _live_text(self, element):
        try:
            return element.text
        except InvalidElementStateException as error:
            message = error.msg or ""
            if (self.platform == "macos" and "Cannot extract the full text of " in message
                    and "Code=10008" in message
                    and "No matches found for Descendants matching type " in message):
                # Mac2 misclassifies a replaced text element. Let the existing
                # bounded observer locate its replacement; never replay input.
                raise StaleElementReferenceException(message) from error
            raise

    def has(self, text):
        return text in self.texts()

    def has_exact_label(self, text):
        root = ElementTree.fromstring(self.tree())
        if self.platform == "macos":
            return any(
                text in (node.get("name"), node.get("label"), node.get("value"))
                and float(node.get("width", 0)) > 0 and float(node.get("height", 0)) > 0
                for node in root.iter("XCUIElementTypeStaticText")
            )
        return any(
            text in (node.get("name"), node.get("text"), node.get("value"))
            and "showing" in node.get("states", "").lower()
            for node in root.iter("label")
        )

    def expect(self, text, timeout=20):
        return wait(lambda: self.has(text), repr(text), timeout=timeout)

    def expect_single_sheet(self, heading):
        modal = "XCUIElementTypeSheet" if self.platform == "macos" else "dialog"

        def visible_count():
            root = ElementTree.fromstring(self.tree())
            def owns_heading(node):
                if heading in (node.get(key) for key in ("name", "label", "value", "title")):
                    return True
                return any(owns_heading(child) for child in node if child.tag != modal)

            sheets = [sheet for sheet in root.iter(modal) if owns_heading(sheet)]
            assert len(sheets) <= 1, f"Duplicate sheet heading {heading!r}"
            return len(sheets) == 1

        wait(visible_count, f"one native sheet with heading {heading!r}")

    def element(self, name, role=None, index=None, *, enabled=None, timeout=20):
        def find():
            target = self._find_element(name, role, index)
            if target is not None and (enabled is None or target.is_enabled() == enabled):
                return target

        state = {None: "accessible", True: "enabled", False: "disabled"}[enabled]
        return wait(find, f"{state} target {name!r} ({role})", timeout)

    def _find_element(self, name, role, index):
        return self._read_accessibles(lambda: self._query_element(name, role, index))

    def _query_element(self, name, role, index):
        if role == "machine":
            matches = self.machine_elements(name)
            assert len(matches) <= 1, f"Ambiguous machine row {name!r}"
            return matches[0] if matches else None
        roles = {
            # SwiftUI's segmented selector and GTK's stack switcher expose
            # their choices differently. GTK also names the content panel.
            "preview_mode": ("*", "page_tab"),
            "button": ("XCUIElementTypeButton", "*[self::push_button or self::button]"),
            "picker": ("XCUIElementTypePopUpButton", "combo_box"),
            "progress": ("XCUIElementTypeProgressIndicator", "progress_bar"),
            "field": ("XCUIElementTypeTextField", "*[self::text or self::entry]"),
            "terminal": ("XCUIElementTypeTextView", "text"),
            "menu": ("XCUIElementTypeMenuItem", "menu_item"),
            "row": ("XCUIElementTypeCell", "*[self::list_item or self::tree_item or self::table_cell]"),
            "disclosure": (
                "XCUIElementTypeDisclosureTriangle",
                "*[self::toggle_button or self::push_button or self::button]",
            ),
            "toggle": (
                "*[self::XCUIElementTypeSwitch or self::XCUIElementTypeCheckBox]",
                "*[self::switch or self::check_box or self::toggle_button]",
            ),
        }
        tag = roles[role][self.platform == "linux"] if role else "*"
        value = literal(name, self.platform)
        screen = "[not(ancestor::XCUIElementTypeTouchBar)]" if self.platform == "macos" else ""
        query = f"//{tag}{screen}[@name={value} or @label={value} or @title={value} or @identifier={value} or @accessibility-id={value} or @description={value} or @placeholderValue={value} or @help={value}]"
        if self.platform == "linux" and role is None:
            # GTK exposes the text inside named buttons and rows as a second accessible.
            # Sibling controls with the same name must still be ambiguous.
            query += (f"[not(self::label and ancestor::*[@name={value}]"
                      "[self::button or self::push_button or self::toggle_button or self::menu_item "
                      "or self::switch or self::check_box or self::radio_button or self::list_item or self::tree_item])]")
            # GtkMenuButton wraps a toggle carrying the same accessible name.
            query += f"[not(self::toggle_button and parent::*[self::button or self::push_button][@name={value}])]"
        if self.platform == "linux" and role == "toggle":
            # AdwSwitchRow exposes the whole row and its nested switch with the
            # same role and name. The row handles clicks across its full width.
            query += f"[not(ancestor::*[self::switch or self::check_box or self::toggle_button][@name={value}])]"
        sheet = "XCUIElementTypeSheet" if self.platform == "macos" else "dialog"
        # The active upgrade sheet nests inside the Settings sheet, which can
        # still report its own Cancel button as displayed in the native tree.
        modal = (f"//{sheet}[not(descendant::{sheet})]" if self.platform == "macos" else
                 "//*[self::dialog or self::alert][not(descendant::*[self::dialog or self::alert])]")

        matches = [e for e in self.session.find_elements(By.XPATH, modal + query) if e.is_displayed()]
        if self.platform == "linux" and len(matches) > 1:
            # Adwaita presents successive dialogs as siblings under the window.
            # The front dialog owns keyboard focus even when its predecessor
            # still reports showing during the transition.
            focused = modal + "[descendant-or-self::*[contains(concat(', ', @states, ', '), ', focused, ')]]"
            front = [e for e in self.session.find_elements(By.XPATH, focused + query) if e.is_displayed()]
            if front:
                matches = front
        if not matches:
            matches = [e for e in self.session.find_elements(By.XPATH, query) if e.is_displayed()]
        if not matches:
            # SwiftUI exposes adjacent text through value and its control
            # through label. Prefer the semantic control; value is only a
            # fallback for targets such as standalone text and menu items.
            matches = [
                e
                for e in self.session.find_elements(By.XPATH, f"//{tag}{screen}[@value={value}]")
                if e.is_displayed()
            ]
        if self.platform == "macos" and role == "menu":
            themed = self.session.find_elements(By.XPATH,
                f"//XCUIElementTypeButton[@identifier={literal('context-menu.' + name, self.platform)}]")
            matches = [element for element in themed if element.is_displayed()] or matches
        if self.platform == "macos" and role == "menu" and len(matches) > 1:
            # Closed menu-bar actions are still in XCTest's tree with
            # zero-area bounds. Choose only the real open menu.
            bounds = [(element, element.rect) for element in matches]
            matches = [element for element, rect in bounds if rect["width"] > 0 and rect["height"] > 0]
        if index is not None:
            return matches[index] if len(matches) > index else None
        if len(matches) > 1:
            raise AssertionError(f"Ambiguous accessible target: {name!r}, role={role}")
        return matches[0] if matches else None

    def machine_elements(self, name):
        # SwiftUI combines the machine name with transient connection status.
        # Scope to the machine list's direct scroll children; outline rows can
        # legitimately have the same name as the machine or a local workspace.
        if self.platform == "linux":
            identity = literal("machine." + name)
            query = f"//*[@accessibility-id={identity} or @description={identity}]"
        else:
            root = ElementTree.fromstring(self.tree())
            targets = []
            for scroll in root.iter("XCUIElementTypeScrollView"):
                for child in scroll:
                    for key in ("value", "label"):
                        value = child.get(key, "")
                        if value == name or value.startswith(name + ", "):
                            targets.append(
                                f"//XCUIElementTypeScrollView/{child.tag}[@{key}={literal(value, self.platform)}]"
                            )
                            break
            if not targets:
                return []
            query = " | ".join(targets)
        return [e for e in self.session.find_elements(By.XPATH, query) if e.is_displayed()]

    def allow_runner_network_consent(self):
        """Handle the hosted runner's real OS consent before a remote UI case."""
        assert self.platform == "macos"
        system_app = "com.apple.UserNotificationCenter"
        if self.session.execute_script("macos: queryAppState", {"bundleId": system_app}) <= 1:
            return
        self.session.execute_script("macos: activateApp", {"bundleId": system_app})
        try:
            source = self.tree()
            if "hosted-compute-" in source and "local networks" in source:
                (self.profile.root / "runner-network-consent.xml").write_text(source)
                self.session.save_screenshot(str(self.profile.root / "runner-network-consent.png"))
                self.click("Allow", "button")
                self.observations.append({"action": "allow_runner_local_network_consent"})
        finally:
            self.session.execute_script("macos: activateApp", {"path": str(self.app)})

    def click(self, name, role=None, index=None):
        notification_action = role == "notification_action"
        if notification_action:
            role = "button"
        if self.platform == "macos" and role == "menu":
            # XCTest requires more than 1 ms. Keep the move short so hovering
            # over another row does not change the menu before the click.
            actions = self._actions(desktop=True, duration=10)

            def enabled_bounds():
                item = self._find_element(name, role, index)
                if item is not None and item.is_enabled():
                    bounds = item.rect
                    if bounds["width"] > 0 and bounds["height"] > 0:
                        return bounds

            # A live menu can replace an item between is_enabled() and rect.
            # Repeat only the observation. Dispatch the physical click once.
            bounds = wait(enabled_bounds, f"enabled menu item {name!r} with visible bounds")
            self._click_bounds(actions, bounds)
            return
        if self.platform == "linux" and role in {"button", "toggle"} and index is None:
            self._reveal_control(name, role)
        # A terminal can accept physical input even when XCTest reports it disabled.
        element = self.element(name, role, index=index, enabled=True if role in {"menu", "button"} else None)
        if self.platform == "linux" and role == "menu":
            # KWin starts a new input synthesizer at (0, 0) for each request.
            # Interpolating from that fictional point leaves the open submenu.
            self._click_bounds(ActionBuilder(self.session, duration=0), element.rect)
            return
        if self.platform == "macos" and role == "disclosure":
            # SwiftUI's disclosure label ignores the default center click.
            # Target its chevron within the observed accessible control bounds.
            bounds = element.rect
            self.session.execute_script("macos: click", {
                "x": bounds["x"] + bounds["width"] * .4,
                "y": bounds["y"] + bounds["height"] * .5,
            })
            wait(lambda: element.get_attribute("value") == "1", f"expanded {name}")
        elif self.platform == "linux" and (role == "disclosure" or notification_action):
            # Adwaita alerts and the slide-up notification overlay can report
            # bounds outside the rendered action. Click its visible label once.
            from .dialogs import screen_target

            prefix = "notification-action" if notification_action else "dialog-disclosure"
            point = screen_target(self, name, prefix=prefix, region=self.window_rect)
            actions = self._actions()
            actions.pointer_action.move_to_location(round(point["x"]), round(point["y"]))
            actions.pointer_action.click()
            actions.perform()
        else:
            self._click_element(element)

    def click_workspace_row(self, name, branch):
        row = ("XCUIElementTypeCell" if self.platform == "macos"
               else "*[self::list_item or self::tree_item or self::table_cell]")
        # Both the machine heading and a project can have the same name.
        # The workspace row also displays its current Git branch.
        def text(value):
            term = literal(value, self.platform)
            return f"@name={term} or @label={term} or @value={term} or @description={term}"

        query = f"//{row}[({text(name)}) or .//*[{text(name)}]][.//*[{text(branch)}]]"

        def target():
            matches = [e for e in self.session.find_elements(By.XPATH, query) if e.is_displayed()]
            assert len(matches) <= 1, f"Multiple workspaces named {name!r} on branch {branch!r}"
            return matches[0] if matches else None

        self._click_element(wait(target, f"workspace {name} on branch {branch}"))

    def _click_element(self, element, button=0):
        if self.platform == "macos" and button == 0 and self.observed_process is None:
            element.click()
            return
        actions = self._actions()
        if self.platform == "linux" or self.observed_process is not None:
            # Resolve accessible bounds for physical desktop input. This also
            # avoids KDE's top-left interpretation of relative element origins.
            self._click_bounds(actions, element.rect, button)
            return
        actions.pointer_action.move_to(element)
        actions.pointer_action.click(button=button)
        actions.perform()

    @staticmethod
    def _click_bounds(actions, bounds, button=0):
        actions.pointer_action.move_to_location(
            round(bounds["x"] + bounds["width"] / 2),
            round(bounds["y"] + bounds["height"] / 2),
        )
        actions.pointer_action.click(button=button)
        actions.perform()

    def fill(self, name, text):
        self._reveal_control(name, "field")
        field = self.element(name, "field")
        self._click_element(field)
        self.chord("cmd+a" if self.platform == "macos" else "ctrl+a")
        self.key("BACKSPACE")
        if self.platform == "macos" and not text.isascii():
            # Native field editors can reinterpret XCTest's synthesized Unicode
            # key codes through the current layout. Paste exact field contents;
            # raw terminal input and composition retain their physical paths.
            self.clipboard(text)
            self.chord("cmd+v")
        else:
            self.type(text)

    def _reveal_control(self, name, role):
        """Scroll a control into its viewport before physical input."""
        root = ElementTree.fromstring(self.tree())
        parents = {child: parent for parent in root.iter() for child in parent}
        if role == "button":
            tags = {"push_button", "button"}
        elif role == "toggle":
            tags = {"switch", "check_box", "toggle_button"}
        else:
            tags = {"XCUIElementTypeTextField"} if self.platform == "macos" else {"text", "entry"}
        matches = [node for node in root.iter() if node.tag in tags and name in (
            node.get("name"), node.get("label"), node.get("description"),
            node.get("identifier"), node.get("accessibility-id"), node.get("placeholderValue"))]
        if role == "toggle":
            # AdwSwitchRow exposes both the row and its nested switch.
            matched = set(matches)
            matches = [node for node in matches if not any(
                other is not node and node in other.iter() for other in matched)]
        if len(matches) != 1:
            # Ordinary lookup handles not-yet-present and ambiguous controls.
            return
        control = matches[0]
        ancestor = parents.get(control)
        scroll_tag = "XCUIElementTypeScrollView" if self.platform == "macos" else "scroll_pane"
        while ancestor is not None and ancestor.tag != scroll_tag:
            # GTK exposes popover controls below the button that owns the
            # popup. Scrolling the anchor's viewport cannot move the popup.
            if self.platform == "linux" and ancestor.tag in {"button", "push_button", "dialog", "menu"}:
                return
            ancestor = parents.get(ancestor)
        if ancestor is None:
            return
        if self.platform == "macos":
            viewport = {key: float(ancestor.get(key, 0)) for key in ("x", "y", "width", "height")}
            target = self.element(name, role)
        else:
            if "showing" not in ancestor.get("states", "").lower():
                return
            target = self.session.find_element(By.XPATH, f"//*[@path={literal(control.attrib['path'])}]")
            scroller = self.session.find_element(By.XPATH, f"//*[@path={literal(ancestor.attrib['path'])}]")
            viewport = scroller.rect
        assert viewport["width"] > 0 and viewport["height"] > 0, "The control's scroll view is hidden"

        def inside():
            bounds = target.rect
            return (viewport["y"] <= bounds["y"] + bounds["height"] / 2
                    <= viewport["y"] + viewport["height"] and target.is_displayed())

        if inside():
            return
        bounds = target.rect
        center_y = viewport["y"] + viewport["height"] / 2
        distance = bounds["y"] + bounds["height"] / 2 - center_y
        center_x = viewport["x"] + viewport["width"] / 2
        observation = {"action": f"reveal_{role}", "name": name, "viewport": viewport,
                       "before": bounds, "distance": distance}
        self.observations.append(observation)
        if self.platform == "macos":
            self.session.execute_script("macos: scroll", {
                "x": center_x, "y": center_y, "deltaX": 0, "deltaY": -distance,
            })
        def reveal():
            if inside():
                return True
            if self.platform == "linux":
                # KWin injects wheel-axis units. GTK determines their pixel
                # distance from the viewport, so measure again after each step.
                current = target.rect
                offset = current["y"] + current["height"] / 2 - center_y
                step = max(-30, min(30, round(offset / 4)))
                actions = ActionBuilder(self.session)
                actions.wheel_action.scroll(round(center_x), round(center_y), 0, step, 120)
                actions.perform()
            return False

        try:
            wait(reveal, f"{role} {name!r} inside its scroll viewport")
        finally:
            try:
                observation["after"] = target.rect
            except Exception as error:  # noqa: BLE001 - preserve the interaction failure
                observation["after_error"] = str(error)

    def field_value(self, name):
        field = self.element(name, "field")
        return field.text if self.platform == "linux" else field.get_attribute("value")

    def type(self, text):
        if not text:
            return
        ordinary = lambda char: char.isascii() or 0xE000 <= ord(char) <= 0xF8FF
        if (self.platform == "macos" and self.native_input_method is None
                and any(not ordinary(char) for char in text)):
            for is_ordinary, characters in groupby(text, key=ordinary):
                chunk = "".join(characters)
                if is_ordinary:
                    self.type(chunk)
                else:
                    self._type_unicode(chunk)
            return
        if self.platform == "macos" and self.native_input_method is not None:
            special = {getattr(Keys, name): name for name in
                       ("ENTER", "ESCAPE", "F6", "TAB", "BACKSPACE", "DELETE", "LEFT", "RIGHT", "UP", "DOWN")}
            request = {"key": special[text]} if text in special else {"text": text}
            helper = Path(__file__).parents[1] / "native/macos/physical-keys.swift"
            result = self.native_input_command([
                "/usr/bin/swift", str(helper), str(self.app), str(self.client_pid()),
                self.native_input_method, json.dumps(request),
            ])
            self.observations.append({"action": "native_physical_input", **json.loads(result.stdout)})
            return
        actions = self._actions()
        if self.platform == "linux":
            # KWin synthesizes the fixture's US physical keymap. GTK's normal
            # Unicode compose sequence commits characters absent from that map.
            for character in text:
                if character.isascii() or 0xE000 <= ord(character) <= 0xF8FF:
                    actions.key_action.send_keys(character)
                else:
                    actions.key_action.key_down(Keys.CONTROL).key_down(Keys.SHIFT)
                    actions.key_action.send_keys("u").key_up(Keys.SHIFT).key_up(Keys.CONTROL)
                    actions.key_action.send_keys(f"{ord(character):x}").send_keys(Keys.ENTER)
        else:
            for character in text:
                physical = self.layout_keys.get(character)
                if physical is None:
                    actions.key_action.send_keys(character)
                    continue
                actions.key_action.key_down(Keys.ALT)
                if physical["shift"]:
                    actions.key_action.key_down(Keys.SHIFT)
                actions.key_action.send_keys(physical["key"])
                if physical["shift"]:
                    actions.key_action.key_up(Keys.SHIFT)
                actions.key_action.key_up(Keys.ALT)
        actions.perform()

    def type_shell_command(self, text):
        # Fixture commands can be long and contain many shifted characters.
        # Post committed text through the native input path on macOS. Cases
        # about physical keys continue to use type, key or chord.
        if self.platform == "macos":
            self._type_unicode(text)
        else:
            self.type(text)

    def _type_unicode(self, text):
        # Avoid XCTest's transient Hex Input source and incomplete surrogate
        # events. Ordinary committed Unicode still crosses the native event
        # boundary; IME composition keeps its separate physical-key path.
        if not self.dialog_active:
            self.activate_owned_client(inspect=True)
        pid = self.dialog_pid if self.dialog_active else self.client_pid()
        helper = Path(__file__).parents[1] / "native/macos/unicode-keys.swift"
        result = self.native_input_command([
            "/usr/bin/swift", str(helper), str(self.app), str(pid), text,
        ])
        self.observations.append({"action": "native_unicode_input", **json.loads(result.stdout)})

    def query_burst(self, name, queries):
        assert queries and all(query.isascii() and query for query in queries)
        self.click(name, "field")
        actions = self._actions()
        modifier = Keys.COMMAND if self.platform == "macos" else Keys.CONTROL
        for query in queries:
            actions.key_action.key_down(modifier).send_keys("a").key_up(modifier)
            actions.key_action.send_keys(query)
        # One physical event stream, with no result waits between replacements.
        actions.perform()
        self.observations.append({"action": "query_burst", "field": name, "queries": list(queries)})

    def open_settings(self):
        if self.platform == "macos":
            self.chord("cmd+,")
        else:
            self.click("settings.open", "button")

    def chord(self, chord):
        parts = chord.split("+")
        key = parts[-1]
        if len(key) != 1:
            key = getattr(Keys, key.upper())
        modifiers = {
            "cmd": Keys.COMMAND,
            "ctrl": Keys.CONTROL,
            "alt": Keys.ALT,
            "shift": Keys.SHIFT,
        }
        actions = self._actions()
        for modifier in parts[:-1]:
            actions.key_action.key_down(modifiers[modifier])
        actions.key_action.send_keys(key)
        for modifier in reversed(parts[:-1]):
            actions.key_action.key_up(modifiers[modifier])
        actions.perform()

    def key(self, name):
        self.type(getattr(Keys, name))

    def window_rect(self):
        if self.platform == "linux":
            return self.session.execute_script("linux: windowRect", {})
        windows = self.session.execute_script("macos: listWindows", {})
        main = [window for window in windows if window.get("isMain")]
        if not main and len(windows) == 1:
            main = windows
        assert len(main) == 1, "Expected one main application window"
        return main[0]["rect"]

    def fit_initial_window(self):
        # AppKit can restore the frame left by a wide-window or Retina case
        # on a smaller desktop. Physical clicks must land inside the display.
        displays = self.session.execute_script("macos: listDisplays", {})
        screens = [display["rect"] for display in displays.values()]

        def contained(frame):
            return any(frame["x"] >= rect["x"] and frame["y"] >= rect["y"]
                       and frame["x"] + frame["width"] <= rect["x"] + rect["width"] + 1
                       and frame["y"] + frame["height"] <= rect["y"] + rect["height"] + 1
                       for rect in screens)

        before = self.window_rect()
        if contained(before):
            return
        primary = next(rect for rect in screens if rect["x"] == 0 and rect["y"] == 0)
        # Use the same physical edge and title-bar drags as the resize journeys.
        width = min(before["width"], primary["width"] - 40)
        height = min(before["height"], primary["height"] - 100)
        y = max(32, min(before["y"], primary["height"] - height - 64))
        self._move_window(20, y)
        self.resize(width, height)
        wait(lambda: contained(self.window_rect()), "entire initial window on the desktop")
        self.observations.append({"action": "fit_initial_window", "before": before,
                                  "after": self.window_rect()})

    def resize(self, width, height):
        if self.platform == "macos":
            current = self.window_rect()
            # CI can restore an 1100-wide window on a 1024-wide display,
            # leaving both resize edges off screen. Bring the left edge into
            # view and leave enough room for an expanding drag.
            origin = 20 + (self.display_origin["x"] if self.display_origin is not None else 0)
            start_left = max(origin, width - current["width"] + origin)
            self._move_window(start_left, current["y"])
            current = self.window_rect()
            if abs(current["width"] - width) > 2:
                # Retina's resize hit area is narrower in logical points.
                # Start just inside its edge; the ordinary scale-1 edge remains
                # the separately proven physical gesture.
                edge = 1 if self.display_origin is not None else -2
                start_x, start_y = current["x"] + edge, current["y"] + current["height"] / 2
                self._window_drag(start_x, start_y,
                                  start_x + current["width"] - width, start_y)
                wait(lambda: abs(self.window_rect()["width"] - width) <= 2,
                     f"native window width {width}")
            self._move_window(origin, current["y"])
            current = self.window_rect()
            if abs(current["height"] - height) > 2:
                start_x, start_y = current["x"] + width / 2, current["y"] + current["height"] - 2
                self._window_drag(start_x, start_y, start_x, current["y"] + height - 2)
        else:
            self.session.execute_script("linux: resizeWindow", {
                "x": 20, "y": 40, "width": width, "height": height,
            })
        wait(lambda: all(abs(self.window_rect()[key] - value) <= 2
                         for key, value in (("width", width), ("height", height))),
             f"native window size {width} by {height}")

    def _window_drag(self, start_x, start_y, end_x, end_y):
        observation = {"action": "window_drag", "before": self.window_rect(),
                       "start": [start_x, start_y], "end": [end_x, end_y]}
        self.observations.append(observation)
        if self.display_origin is not None or self.observed_process is not None:
            # The native coordinate gesture anchors to the AUT screen and
            # stops moving on a secondary Retina output. Viewport event paths
            # preserve global logical coordinates. No pause items: the pinned
            # upstream pointer compiler has a broken pause look-back loop.
            actions = ActionBuilder(self.session, mouse=PointerInput("mouse", "desktop-pointer"))
            actions.pointer_action.move_to_location(round(start_x), round(start_y))
            actions.pointer_action.pointer_down()
            actions.pointer_action.move_to_location(round(end_x), round(end_y))
            actions.pointer_action.pointer_up()
            actions.perform()
        else:
            self.session.execute_script("macos: hover", {"x": start_x, "y": start_y})
            self.session.execute_script("macos: clickAndDragAndHold", {
                "startX": start_x, "startY": start_y, "endX": end_x, "endY": end_y,
                "duration": 0.5, "holdDuration": 0.6,
            })
        observation["after"] = self.window_rect()
        return observation["after"]

    def _move_window(self, x, y):
        current = self.window_rect()
        if abs(current["x"] - x) <= 2 and abs(current["y"] - y) <= 2:
            return
        # AppKit can constrain the origin by a few points when fitting an
        # oversized window or moving it on the secondary Retina display.
        tolerance = 10 if self.display_origin is not None else 4

        def positioned(actual):
            return abs(actual["x"] - x) <= tolerance and abs(actual["y"] - y) <= tolerance

        def drag_from(frame):
            anchor_x, anchor_y = frame["x"] + 115, frame["y"] + 12
            return self._window_drag(anchor_x, anchor_y, anchor_x + x - frame["x"], anchor_y + y - frame["y"])

        after = drag_from(current)
        if self.display_origin is not None and after != current and not positioned(after):
            # Crossing backing scales can leave a residual offset. Move only the observed remainder.
            drag_from(after)
        wait(lambda: positioned(self.window_rect()), f"native window position {x}, {y}")

    def begin_composition(self):
        assert self.composition is None, "Composition is already in progress"
        if self.platform == "macos":
            # The native US/ABC dead key starts AppKit marked text.
            self.chord("alt+e")
        else:
            # GTK's built-in input method keeps these digits as preedit until
            # Enter commits them. This crosses the same toolkit IM boundary.
            self.chord("ctrl+shift+u")
            self.type("e9")
        self.composition = "acute-e"

    def finish_composition(self, commit=True):
        assert self.composition == "acute-e", "No native composition is in progress"
        if commit:
            self.type("e") if self.platform == "macos" else self.key("ENTER")
        else:
            self.key("ESCAPE")
        self.composition = None

    def context(self, name, role=None):
        # A GTK window title can repeat the selected workspace’s name.
        # Its sidebar row owns the workspace context menu.
        row = self._find_element(name, "row", None) if self.platform == "linux" and role is None else None
        self._click_element(row if row is not None else self.element(name, role), button=2)

    def middle(self, name):
        self._click_element(self.element(name), button=1)

    def drag(self, source, target, target_x=0.5, target_y=0.5, role=None):
        start_element, end_element = self.element(source, role), self.element(target, role)
        if self.platform == "macos":
            # Mac2 4.6.1's W3C pointer-move synthesizer loops indefinitely
            # when the preceding item is a pause. Use its native XCTest
            # gesture, resolving both accessible rectangles before pressing.
            start, end = start_element.rect, end_element.rect
            self.session.execute_script(
                "macos: clickAndDragAndHold",
                {
                    "startX": start["x"] + start["width"] / 2,
                    "startY": start["y"] + start["height"] / 2,
                    "endX": end["x"] + end["width"] * target_x,
                    "endY": end["y"] + end["height"] * target_y,
                    "duration": 0.5,
                    "holdDuration": 0.6,
                },
            )
            return
        actions = ActionBuilder(self.session)
        start, end = start_element.rect, end_element.rect
        actions.pointer_action.move_to_location(
            round(start["x"] + start["width"] / 2),
            round(start["y"] + start["height"] / 2),
        ).pointer_down().pause(0.5).move_to_location(
            round(end["x"] + end["width"] * target_x),
            round(end["y"] + end["height"] * target_y),
        ).pause(0.6).pointer_up()
        actions.perform()

    def clipboard(self, text=None):
        if self.clipboard_owner is not self:
            return self.clipboard_owner.clipboard(text)
        if self.platform == "linux":
            import base64
            from .clipboard import linux_clipboard

            text_mime = "text/plain;charset=utf-8"
            if text is None:
                saved = linux_clipboard("capture", self.profile)
                for mime in (text_mime, "text/plain", "UTF8_STRING"):
                    if mime in saved:
                        return base64.b64decode(saved[mime]).decode("utf-8")
                return ""
            if self.saved_binary_clipboard is None:
                self.saved_binary_clipboard = linux_clipboard("capture", self.profile)
            return linux_clipboard("restore", self.profile, {
                text_mime: base64.b64encode(text.encode("utf-8")).decode("ascii"),
            })
        if text is None:
            return subprocess.run(
                ["/usr/bin/pbpaste"], check=True, capture_output=True, text=True, timeout=10
            ).stdout
        if self.saved_clipboard is None:
            self.saved_clipboard = self._mac_clipboard("capture")
        subprocess.run(["/usr/bin/pbcopy"], input=text, text=True, check=True, timeout=10)

    def restore_clipboard(self):
        if self.saved_binary_clipboard is not None:
            from .clipboard import linux_clipboard

            linux_clipboard("restore", self.profile, self.saved_binary_clipboard)
            self.saved_binary_clipboard = None
        if self.saved_clipboard is not None:
            self._mac_clipboard("restore", self.saved_clipboard)
            self.saved_clipboard = None

    def clipboard_image(self, kind, image, text=None):
        from .clipboard import linux_clipboard, representations

        owner = self.clipboard_owner
        contents = representations(self.platform, kind, image, text)
        if self.platform == "macos":
            if owner.saved_clipboard is None:
                owner.saved_clipboard = owner._mac_clipboard("capture")
            owner._mac_clipboard("restore", contents)
        else:
            if owner.saved_binary_clipboard is None:
                owner.saved_binary_clipboard = linux_clipboard("capture", owner.profile)
            linux_clipboard("restore", owner.profile, contents)

    def _mac_clipboard(self, action, data=None):
        helper = Path(__file__).parents[1] / "native/macos/clipboard.swift"
        result = subprocess.run(
            ["/usr/bin/swift", str(helper), action],
            input=json.dumps(data) if data is not None else None,
            text=True,
            capture_output=True,
            check=True,
            timeout=30,
        )
        return json.loads(result.stdout) if action == "capture" else None
