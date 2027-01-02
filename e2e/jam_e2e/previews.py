"""Drive terminal file links and observe the drawer through the native desktop."""

import base64
import io
import json
import shlex
import shutil
import subprocess
import time
from functools import cache
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter, ImageStat
from selenium.webdriver.common.keys import Keys

from .dialogs import screen_target, screenshot
from .driver import wait
from .remote import peer_command


def open_file(jam, recipe, remote=False):
    profile, ui = jam.profile, jam.ui
    filename = {
        "text": "./notes.txt", "line": "notes.md:2:4", "markdown": "notes.md", "html": "index.htm",
        "csv": "samples.CSV", "large": "large.md", "pdf": "pages.PDF", "image": "image.png", "movie": "clip.mp4", "quicktime": "clip.mov",
        "quoted": '"sample notes.txt"', "git_modified": "sample.rs", "git_new": "sample.rs",
    }[recipe]
    if remote:
        if recipe == "text":
            # A same-named local file makes wrong-host resolution observable.
            (profile.repo / filename).write_text("Local-only preview content\n")
            peer_command(profile, "cd project && printf 'Remote-only preview content\n' > notes.txt")
        elif recipe == "markdown":
            image = io.BytesIO()
            Image.new("RGB", (180, 100), "#fb00fb").save(image, format="PNG")
            data = base64.b64encode(image.getvalue()).decode()
            doc = '# Remote heading\n\n<p align="center"><img src="assets/image.png" width="180"></p>'
            peer_command(profile, "cd project && mkdir -p assets && printf %s " + shlex.quote(doc)
                         + " > notes.md && printf %s " + data + " | base64 -d > assets/image.png")
        elif recipe == "movie":
            clip = Path(__file__).parents[1] / "fixtures/media/progress.mp4"
            data = base64.b64encode(clip.read_bytes()).decode()
            peer_command(profile, "cd project && printf %s " + data + " | base64 -d > clip.mp4")
        else:
            raise ValueError(f"Unknown remote preview recipe {recipe}")
    elif recipe in {"text", "quoted"}:
        (profile.repo / filename.strip('"')).write_text("Private drawer content\n")
    elif recipe == "html":
        Image.new("RGB", (1600, 1000), "#fb00fb").save(profile.repo / "example.png")
        # Keep the heading in the first Raw page. The script and thumbnail
        # require a formatted read beyond 2 MiB, including a split UTF-8 character.
        first = "<h1>Gallery heading</h1>\n<!--"
        line = "x" * 63 + "\n"
        block = line * (512 * 1024 // len(line))
        padding = block[: -len(first) - 1] + "🌈" + block * 4
        (profile.repo / filename).write_text(
            first + padding + """-->
<script>
  const heading = document.querySelector("h1");
  heading.textContent = "Checking sandbox";
  const fresh = localStorage.length === 0 && sessionStorage.length === 0;
  localStorage.setItem("theme", "dark");
  if (fresh && localStorage.getItem("theme") === "dark" && self !== top && self.origin === "null") {
    fetch("data:text/plain,test").catch(() => heading.textContent = "Interactive gallery");
  }
</script>
"""
            '<a href="example.png"><img alt="Example" width="160" src="example.png"></a>\n'
        )
    elif recipe in {"markdown", "line"}:
        (profile.repo / "notes.md").write_text(
            "# Fixture heading\n**Source marker**\n\n| Field | Value |\n|---|---|\n| Fruit | Pear |\n"
            "\n```mermaid\ngraph LR\nNorth --> South\n```\n"
        )
    elif recipe in {"git_modified", "git_new"}:
        path = profile.repo / filename
        if recipe == "git_modified":
            path.write_text("// committed preview marker\n")
            git = ["git", "-C", str(profile.repo)]
            subprocess.run([*git, "add", "--", filename], check=True)
            subprocess.run([*git, "-c", "user.name=Jam fixture", "-c", "user.email=fixture@example.test",
                            "-c", "commit.gpgSign=false", "commit", "-m", "Preview base", "--", filename], check=True)
        path.write_text("// working preview marker\n")
    elif recipe == "pdf":
        first = Image.new("RGB", (380, 1140), "#fb00fb")
        # The final page is too short to scroll all the way to the top.
        second = Image.new("RGB", (380, 220), "#00fbfb")
        first.save(profile.repo / filename, "PDF", save_all=True, append_images=[second])
    elif recipe == "csv":
        # The second page crosses a 64 KiB read boundary and the file exceeds
        # the size at which Markdown falls back to Raw.
        with (profile.repo / filename).open("w", encoding="utf-8", newline="") as stream:
            stream.write('Station,Code,Notes\r\n"Harbor, ""East""",007,"two\nlines"\r\n')
            stream.write(("North,012," + "a" * 250 + "\r\n") * 248)
            stream.write("Lakeside,045,Open\r\n")
            stream.write("South,010,Measuring latency\r\n" * 100000)
    elif recipe == "large":
        (profile.repo / filename).write_bytes(b"First page\n" + (b"x" * 100 + b"\n") * 3200 + b"Later source marker\n" + b"other line\n" * 200_000)
    elif recipe == "image":
        Image.new("RGB", (180, 100), "#fb00fb").save(profile.repo / filename)
    else:
        media = Path(__file__).parents[1] / "fixtures/media" / ("progress" + Path(filename).suffix)
        shutil.copyfile(media, profile.repo / filename)

    # The printed anchor has a fixed number of character cells. Clearing the
    # terminal removes any duplicate appearing in echoed input on a remote PTY.
    command = "printf '\\033[2J\\033[H%s\\n' " + shlex.quote("PREVIEW   " + filename)
    if remote:
        jam.remote_shell(command)
    else:
        jam.run(command)
    if recipe in {"movie", "quicktime"}:
        ui.make_room_for_player()
    anchor = screen_target(ui, "PREVIEW", prefix="file-link", bounds=True, terminal=True)
    x = round(anchor["x"] + anchor["width"] * 12 / 7)
    y = round(anchor["y"] + anchor["height"] / 2)
    (profile.repo / "file-link-click.json").write_text(json.dumps({"x": x, "y": y, "file": filename}))
    if ui.platform == "macos":
        ui.activate_owned_client(inspect=True)
        # Apply the Control modifier to the same native click event.
        ui.session.click(x, y, control=True)
    else:
        actions = ui._actions()
        actions.pointer_action.move_to_location(x, y).click()
        actions.key_action.key_down(Keys.CONTROL).pause().pause().key_up(Keys.CONTROL)
        actions.perform()


def preview_pixels(jam, color, reveal_controls=False, click=False, *, movie=False):
    red, green = {"magenta": (255, 0), "cyan": (0, 255)}[color]
    ui = jam.ui

    def frame():
        png = ui.session.get_screenshot_as_png()
        image = Image.open(io.BytesIO(png)).convert("RGB")
        small = image.resize((image.width // 4, image.height // 4), Image.Resampling.NEAREST)
        # The same cyan video frame has red=130 on a wide-gamut Mac display
        # and red=68 in sRGB. Compare to the fixture in its own color space.
        if profile := image.info.get("icc_profile"):
            from PIL import ImageCms

            small = ImageCms.profileToProfile(
                small, ImageCms.ImageCmsProfile(io.BytesIO(profile)), ImageCms.createProfile("sRGB")
            )
        r, g, b = small.split()
        mask = ImageChops.darker(r.point(lambda v: 255 if abs(v - red) < 75 else 0),
                                g.point(lambda v: 255 if abs(v - green) < 75 else 0))
        mask = ImageChops.darker(mask, b.point(lambda v: 255 if v > 205 else 0))
        if movie and ui.platform == "macos":
            # The inline AVKit player also presents these decoded sRGB
            # colors at 60% brightness. Allow only a small rounding margin.
            rgb = {"magenta": (249, 52, 255), "cyan": (70, 253, 255)}[color]
            reference = Image.new("RGB", small.size, tuple(round(v * .6) for v in rgb))
            dr, dg, db = ImageChops.difference(small, reference).split()
            delta = ImageChops.lighter(ImageChops.lighter(dr, dg), db)
            dimmed = delta.point(lambda v: 255 if v < 6 else 0)
            mask = ImageChops.lighter(mask, dimmed)
        # A solid movie or image occupies a region larger than a dock icon.
        mask = mask.filter(ImageFilter.MinFilter(13))
        if mask.histogram()[255] < 100:
            return None
        (jam.profile.repo / f"preview-frame-{color}.png").write_bytes(png)
        left, top, right, bottom = mask.getbbox()
        x, y = (left + right) / 2, (top + bottom) / 2
        return x * 4, y * 4, image.size

    x, y, size = wait(frame, f"{color} preview frame", timeout=25)
    if reveal_controls or click:
        if ui.platform == "macos":
            displays = ui.session.displays()
            (display,) = displays.values()
            bounds = display["rect"]
            x = bounds["x"] + x * bounds["width"] / size[0]
            y = bounds["y"] + y * bounds["height"] / size[1]
        else:
            x, y = x / ui.capture_scale, y / ui.capture_scale
        if click:
            if ui.platform == "macos":
                ui.session.click(x, y)
            else:
                actions = ui._actions()
                actions.pointer_action.move_to_location(round(x), round(y)).click()
                actions.perform()
        else:
            ui.hover(x, y)


def set_playback(ui, playing):
    if ui.platform == "macos":
        # AVKit exposes one checkbox for both actions.
        def checked():
            return ui.element("play/pause", "toggle").get_attribute("value") == "1"

        assert checked() != playing, "The player was already in the requested state"
        ui.click("play/pause", "toggle")
        wait(lambda: checked() == playing, "native playback control changed state")
    else:
        def pause_button():
            # GtkMediaControls uses a pause icon. Some GTK versions expose
            # its accessible name as "Stop". Both toggle the same stream.
            for name in ("Pause", "Stop"):
                button = ui._find_element(name, "button", None)
                if button is not None and button.is_enabled():
                    return button

        if playing:
            ui.click("Play", "button")
            wait(pause_button, "movie is playing")
        else:
            ui._click_element(wait(pause_button, "movie pause control"))
            ui.element("Play", "button")


RENDERER_UNAVAILABLE = "Preview renderer unavailable on this desktop"


@cache
def supports_web_sandbox(platform):
    if platform != "linux":
        return True
    # A working namespace requires the full rendering contract. When namespaces
    # are restricted, some container runtimes can still run the system WebKit.
    bwrap = shutil.which("bwrap")
    if bwrap and subprocess.run(
        [bwrap, "--unshare-user", "--ro-bind", "/", "/", "/usr/bin/true"],
        capture_output=True, timeout=10,
    ).returncode == 0:
        return True
    probe = Path(__file__).parents[1] / "environments/linux/check_webview.py"
    result = subprocess.run(["/usr/bin/python3", str(probe)], capture_output=True, timeout=15)
    if result.returncode > 1:
        raise RuntimeError(f"WebKit environment probe failed: {result.stderr.decode(errors='replace')}")
    return result.returncode == 0


def check_raw_only(ui):
    formatted = ui.element("Formatted", "preview_mode")
    assert not formatted.is_enabled(), "Formatted should explain why the renderer cannot run"
    assert formatted.get_attribute("description") == RENDERER_UNAVAILABLE
    ui.element("Raw", "preview_mode", enabled=True)


def find_preview(ui, query, expected, *, toggle=False):
    ui.chord("cmd+f" if ui.platform == "macos" else "ctrl+f")
    ui.fill("Find in preview", query)
    ui.expect(expected)
    if toggle:
        ui.chord("cmd+f" if ui.platform == "macos" else "ctrl+f")
    else:
        ui.key("ESCAPE")
    wait(lambda: not ui.has("Find in preview"), "dismiss only preview search")


def check_markdown_modes(ui):
    supported = supports_web_sandbox(ui.platform)
    if supported:
        ui.expect("Fixture heading")
        ui.expect("Pear")
        # A visible drawer must leave the originating terminal's shortcut alone.
        shortcut = "cmd+f" if ui.platform == "macos" else "ctrl+f"
        ui.chord(shortcut)
        ui.expect("Find in pane history")
        ui.chord(shortcut)
        wait(lambda: not ui.has("Find in pane history"), "toggle terminal search")
        ui.click("Formatted", "preview_mode")
        find_preview(ui, "pear", "1/1", toggle=True)
    else:
        check_raw_only(ui)
    # Focus the preview even when it opened in Raw mode without a renderer.
    ui.click("Raw", "preview_mode")
    ui.expect("| Fruit | Pear |")
    ui.expect("North --> South")
    if ui.platform == "linux":
        ui.click("Text size")
        ui.click("18 px")
        ui.expect("18 px")
        ui.click("Expand preview", "button")
        ui.expect_single_sheet("18 px")
        ui.click("Text size")
        ui.click("14 px")
        ui.expect_single_sheet("14 px")
        ui.click("Close preview", "button")
        ui.expect("18 px")
        ui.click("Raw", "preview_mode")
    find_preview(ui, "absent-87943", "No match")
    if supported:
        ui.click("Formatted", "preview_mode")
        ui.expect("Fixture heading")
        wait(lambda: not ui.has("Text size"), "hide source text size in formatted mode")
        wait(lambda: not ui.has("| Fruit | Pear |"), "formatted table replaces its source")

    # A clipped button can still report visible in both native trees.
    window = ui.window_rect()
    close = ui.element("Close preview", "button").rect
    frame, _ = screenshot(ui, "preview-frame-markdown", window)
    assert window["x"] <= close["x"] and close["x"] + close["width"] <= window["x"] + window["width"], (
        "Close preview must fit inside the window", close, window)
    if ui.platform == "linux":
        # GTK can expose the button but paint a blank symbolic icon.
        x = round((close["x"] + close["width"] / 2 - window["x"]) * ui.capture_scale)
        y = round((close["y"] + close["height"] / 2 - window["y"]) * ui.capture_scale)
        r = round(8 * ui.capture_scale)
        low, high = frame.crop((x - r, y - r, x + r, y + r)).convert("L").getextrema()
        assert high - low > 40, "Close preview must show a visible X"


def check_html_modes(jam):
    ui = jam.ui
    supported = supports_web_sandbox(ui.platform)
    source = "<h1>Gallery heading</h1>"
    if supported:
        ui.expect("Gallery heading")
        wait(lambda: not ui.has(source), "HTML opens formatted")
        ui.click("Formatted", "preview_mode")
        find_preview(ui, "gallery heading", "1/1")
        if ui.platform == "linux":
            ui.click("Page zoom")
            ui.click("125%")
            ui.expect("125%")
        ui.click("Raw", "preview_mode")
        if ui.platform == "linux":
            wait(lambda: not ui.has("Page zoom"), "hide HTML zoom in Raw")
    else:
        check_raw_only(ui)
    ui.expect(source)
    if supported:
        ui.click("Formatted", "preview_mode")
        ui.expect("Gallery heading")
        wait(lambda: not ui.has(source), "formatted HTML replaces its source")
        # Click the visible thumbnail. WebKitGTK reports its coordinates
        # relative to the document rather than the window.
        preview_pixels(jam, "magenta", click=True)
        ui.element("100%", "button")
        ui.click("Back", "button")
        ui.expect("Gallery heading")
        if ui.platform == "linux":
            ui.expect("125%")
        ui.click("Expand preview", "button")
        ui.expect_single_sheet("Close preview")
        if ui.platform == "linux":
            ui.expect_single_sheet("100%")
            ui.click("Page zoom")
            ui.click("150%")
            ui.expect_single_sheet("150%")
        preview_pixels(jam, "magenta", click=True)
        ui.expect_single_sheet("Back")
        ui.element("100%", "button")
        ui.click("Close preview", "button")
        ui.element("Expand preview", "button", enabled=True)
        ui.expect("Gallery heading")
        if ui.platform == "linux":
            ui.expect("125%")

        # A cancelled draft leaves the live preview alone. Saving either way
        # replaces the already open page, without reopening the file.
        jam.settings("Integrations")
        ui.click("Allow JavaScript", "toggle")
        ui.click("Cancel", "button")
        ui.expect("Gallery heading")
        for enabled, heading in [(True, "Interactive gallery"), (False, "Gallery heading")]:
            jam.settings("Integrations")
            ui.click("Allow JavaScript", "toggle")
            jam.save()
            jam.expect_config("html_preview_javascript", enabled)
            ui.expect(heading)
            ui.click("Formatted", "preview_mode")
            find_preview(ui, heading, "Found" if enabled else "1/1")


def click_web_button(ui, name):
    if ui.platform != "macos":
        ui.click(name, "button")
        return

    # AppKit's point lookup can fail for a button in WebKit's content process.
    # Confirm the real pointer reaches the named button by observing its CSS
    # hover fill. Both preview toolbars highlight only enabled controls.
    bounds = ui.element(name, "button", enabled=True).rect
    x = bounds["x"] + bounds["width"] / 2
    y = bounds["y"] + bounds["height"] / 2

    def stable_pixels():
        button = ui.element(name, "button", enabled=True)
        if button.rect != bounds:
            return None
        pixels = button.screenshot_as_png
        time.sleep(.075)
        if button.rect == bounds and button.screenshot_as_png == pixels:
            return Image.open(io.BytesIO(pixels)).convert("L")

    ui.hover(x, y - bounds["height"])
    before = wait(stable_pixels, f"stable {name} button")
    ui.hover(x, y)

    def highlighted():
        after = stable_pixels()
        if after is None or after.size != before.size:
            return False
        # A toolbar fill changes most of the button, unlike a blinking caret.
        return ImageStat.Stat(ImageChops.difference(before, after)).median[0] > 5

    wait(highlighted, f"pointer highlights {name}")
    ui.session.click(x, y)


def check_table(ui):
    if not supports_web_sandbox(ui.platform):
        check_raw_only(ui)
        ui.expect("Station,Code,Notes")
        return
    ui.expect('Harbor, "East"', timeout=65)
    ui.expect("007")

    def delimiter(value):
        ui.expect("Delimiter, " + value)
        if ui.platform == "linux":
            # The embedded WebKit combo box has document-relative coordinates.
            # Use the native preview title and bottom of the window as anchors.
            title = ui.element("samples.CSV", "pane_label").rect
            window = ui.window_rect()
            actions = ui._actions()
            actions.pointer_action.move_to_location(
                round(title["x"] + 20), round(window["y"] + window["height"] - 22)).click()
            actions.perform()
        else:
            ui.click("Delimiter, " + value)

    delimiter("Comma")
    ui.expect("Semicolon")
    screenshot(ui, "preview-frame-delimiter", ui.window_rect())
    ui.key("DOWN")
    ui.key("ENTER")
    ui.expect("Station,Code,Notes")
    delimiter("Semicolon")
    ui.expect("Comma")
    ui.key("UP")
    ui.key("ENTER")
    # The unparsed row also contains 007. Wait for the selection to change
    # before paging so the quoted newline stays inside the first data row.
    ui.expect("Delimiter, Comma")
    ui.expect("007")
    click_web_button(ui, "Next rows")
    ui.expect("Lakeside")
    ui.click("Expand preview", "button")
    ui.expect_single_sheet("Close preview")
    ui.expect("Lakeside")
    click_web_button(ui, "Previous rows")
    ui.expect('Harbor, "East"', timeout=65)
    find_preview(ui, "lakeside", "Row 251")
    ui.expect("Lakeside")
    click_web_button(ui, "Previous rows")
    ui.expect('Harbor, "East"', timeout=65)
    ui.click("Close preview", "button")
    ui.element("Expand preview", "button", enabled=True)
    ui.click("Raw", "preview_mode")
    ui.expect("Station,Code,Notes")
    ui.click("Formatted", "preview_mode")
    ui.expect('Harbor, "East"', timeout=65)


def check_pdf(jam):
    ui = jam.ui
    if not supports_web_sandbox(ui.platform):
        ui.expect(RENDERER_UNAVAILABLE)
        return

    def expect_fit(expected):
        from xml.etree import ElementTree

        def matches():
            if ui.platform == "macos":
                return ui.element("Fit width").get_attribute("value") == str(int(expected))
            root = ElementTree.fromstring(ui.tree())
            button = root.find(".//toggle_button[@name='Fit width']")
            return button is not None and ("pressed" in button.get("states", "")) == expected

        wait(matches, f"PDF fit width selected = {expected}")

    preview_pixels(jam, "magenta")
    expect_fit(True)
    click_web_button(ui, "Next page")
    preview_pixels(jam, "cyan")
    ui.element("Previous page", "button", enabled=True)
    click_web_button(ui, "Zoom in")
    expect_fit(False)
    ui.click("Expand preview", "button")
    ui.expect_single_sheet("Close preview")
    preview_pixels(jam, "cyan")
    find_preview(ui, "absent-87943", "No match")
    expect_fit(True)
    click_web_button(ui, "Zoom in")
    expect_fit(False)
    ui.click("Fit width")
    expect_fit(True)
    click_web_button(ui, "Previous page")
    ui.element("Next page", "button", enabled=True)
    preview_pixels(jam, "magenta")
    ui.click("Close preview", "button")
    ui.element("Expand preview", "button", enabled=True)
    preview_pixels(jam, "magenta")
    expect_fit(False)

    # A zoom chosen in the sheet must survive reopening without replacing
    # the drawer's fit setting.
    ui.click("Fit width")
    expect_fit(True)
    ui.click("Expand preview", "button")
    ui.expect_single_sheet("Close preview")
    expect_fit(True)
    click_web_button(ui, "Zoom in")
    expect_fit(False)
    ui.click("Close preview", "button")
    ui.element("Expand preview", "button", enabled=True)
    expect_fit(True)
    ui.click("Expand preview", "button")
    ui.expect_single_sheet("Close preview")
    expect_fit(False)
    ui.click("Close preview", "button")
    ui.element("Expand preview", "button", enabled=True)


def check_remote_markdown(jam):
    ui = jam.ui
    ui.expect("Remote heading")
    if supports_web_sandbox(ui.platform):
        preview_pixels(jam, "magenta")
    else:
        check_raw_only(ui)
        ui.expect('src="assets/image.png"')


def check_git_comparison(ui):
    if supports_web_sandbox(ui.platform):
        ui.expect("HEAD")
        ui.expect("Working Tree")
        screenshot(ui, "preview-frame-git", ui.window_rect())
    else:
        ui.expect(RENDERER_UNAVAILABLE)


def check_integrations(ui, expected):
    from xml.etree import ElementTree

    from .cases import PREVIEW_INTEGRATIONS

    needs_fallback = expected == "Available" and not supports_web_sandbox(ui.platform)

    def ready():
        root = ElementTree.fromstring(ui.tree())
        if needs_fallback:
            expected_rows = dict.fromkeys(PREVIEW_INTEGRATIONS, expected)
            for name in ("PDF documents", "HTML", "Formatted Markdown", "Mermaid diagrams"):
                expected_rows[name] = RENDERER_UNAVAILABLE
            visible_rows = [
                {node.get("name") for node in row.iter()
                 if "showing" in node.get("states", "").lower()}
                for row in root.iter("list_item")
            ]
            return all(any({name, status} <= row for row in visible_rows)
                       for name, status in expected_rows.items())
        rows = [node for node in root.iter()
                if expected in (node.get("name"), node.get("label"), node.get("value"),
                                node.get("description"))]
        if ui.platform == "macos":
            rows = [node for node in rows if float(node.get("width", 0)) > 0
                    and float(node.get("height", 0)) > 0]
        else:
            rows = [node for node in rows if "showing" in node.get("states", "").lower()]
        return len(rows) == len(PREVIEW_INTEGRATIONS)

    wait(ready, f"all preview integrations report {expected}")

def scroll_source_to(ui, marker, direction):
    source = ui.element("File source", "terminal")
    ui._click_element(source)
    if ui.platform == "macos":
        ui.session.wait_for_text_area("File source")

    def reached():
        if ui.has(marker):
            return True
        # Move to the edge of the buffered text. Normal scrolling loads the next chunk.
        if ui.platform == "macos":
            ui.chord("cmd+" + direction)
        else:
            ui.chord("ctrl+" + ("end" if direction == "down" else "home"))
        return False
    wait(reached, f"source scroll reaches {marker}", timeout=60)
