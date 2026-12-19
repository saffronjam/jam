"""Observe actual terminal pixels independently of accessible text and CLI capture."""

import io
import json
import shutil
import subprocess
import shlex
import sys
import time
from functools import lru_cache
from pathlib import Path

from PIL import Image, ImageChops, ImageOps, ImageStat

from .driver import wait


def terminal_pixels(ui):
    return surface_pixels(ui, "Terminal", "terminal", 0)


def theme_pixels(jam, memory, name, reference=None, relation=None):
    def observe():
        png, _ = terminal_pixels(jam.ui)
        image = Image.open(io.BytesIO(png)).convert("RGB")
        median = ImageStat.Stat(image).median
        if reference is not None:
            baseline = memory["theme_colors"][reference]
            distance = max(abs(current - previous) for current, previous in zip(median, baseline))
            if relation == "same" and distance > 4 or relation == "different" and distance < 9:
                return None
        return png, median

    png, median = wait(observe, f"native terminal colors for {name}")
    memory.setdefault("theme_colors", {})[name] = median
    root = jam.profile.repo
    (root / f"visual-theme-{name}.png").write_bytes(png)
    (root / "visual-theme-colors.json").write_text(json.dumps(memory["theme_colors"], indent=2))


def surface_pixels(ui, name, role, index=None):
    capture, bounds = surface_sampler(ui, name, role, index)
    return capture(), bounds


def surface_sampler(ui, name, role, index=None):
    surface = ui.element(name, role, index=index)
    bounds = surface.rect
    if ui.platform == "macos":
        # WindowServer supplies physical pixels for the logical bounds.
        return lambda: surface.screenshot_as_png, bounds
    # AT-SPI bounds are logical points; the real compositor screenshot contains
    # physical output pixels, including fractional scaling.
    scale = ui.capture_scale
    box = (round(bounds["x"] * scale), round(bounds["y"] * scale),
           round((bounds["x"] + bounds["width"]) * scale),
           round((bounds["y"] + bounds["height"]) * scale))

    def crop():
        screen = Image.open(io.BytesIO(ui.session.get_screenshot_as_png()))
        assert 0 <= box[0] < box[2] <= screen.width and 0 <= box[1] < box[3] <= screen.height
        output = io.BytesIO()
        screen.crop(box).save(output, format="PNG")
        return output.getvalue()

    return crop, bounds


def terminal_text(ui, expected, appearance=None):
    assert appearance in {None, "light", "dark"}
    executable = shutil.which("tesseract")
    assert executable, "Visual acceptance requires Tesseract OCR and its English language data"
    root = ui.profile.repo
    prefix = f"visual-{len(list(root.glob('visual-*-observation.json'))) + 1:03}"
    version = subprocess.run([executable, "--version"], check=True, capture_output=True,
                             text=True, timeout=10).stdout.splitlines()[0]
    observations = []

    def rendered():
        png, bounds = terminal_pixels(ui)
        (root / (prefix + "-terminal.png")).write_bytes(png)
        image = Image.open(io.BytesIO(png)).convert("RGB")
        assert image.width > 0 and image.height > 0, "Terminal screenshot is empty"
        median = ImageStat.Stat(image.convert("L")).median[0]
        # Preserve the native pixels as evidence, alongside the enlarged OCR
        # input. Enlargement does not supply text from accessibility or state.
        ocr = ImageOps.invert(image) if median < 128 else image
        ocr = ocr.resize((ocr.width * 2, ocr.height * 2), Image.Resampling.LANCZOS)
        # Tesseract needs a border around tightly cropped text. The terminal
        # starts its first glyph at the image edge; native pixels stay intact.
        ocr = ImageOps.expand(ocr, border=20, fill=tuple(ImageStat.Stat(ocr).median))
        ocr.save(root / (prefix + "-ocr.png"))
        result = subprocess.run(
            [executable, str(root / (prefix + "-ocr.png")), "stdout", "-l", "eng", "--psm", "6"],
            check=True, capture_output=True, text=True, timeout=15,
        )
        text = " ".join(result.stdout.split())
        observation = {"bounds": bounds, "pixels": list(image.size), "median_luminance": median,
                       "ocr": text, "stderr": result.stderr}
        observations.append(observation)
        (root / (prefix + "-observation.json")).write_text(json.dumps({
            "engine": version, "expected": expected, "appearance": appearance,
            "observations": observations,
        }, indent=2))
        theme_matches = appearance is None or (median > 128 if appearance == "light" else median < 128)
        return expected in text and theme_matches

    wait(rendered, f"actual terminal pixels show {expected!r} in {appearance or 'current'} appearance")


_PROBE_COLORS = {"before": (24, 169, 78), "partial": (236, 18, 174), "after": (28, 108, 232)}


@lru_cache(maxsize=2)
def _display_colors(profile):
    # The probe emits sRGB colors. Transform only the three reference
    # pixels so color management does not slow down frame sampling.
    if not profile:
        return _PROBE_COLORS
    from PIL import ImageCms

    swatches = Image.new("RGB", (len(_PROBE_COLORS), 1))
    swatches.putdata(list(_PROBE_COLORS.values()))
    display = ImageCms.ImageCmsProfile(io.BytesIO(profile))
    converted = ImageCms.profileToProfile(swatches, ImageCms.createProfile("sRGB"), display)
    return {name: converted.getpixel((i, 0)) for i, name in enumerate(_PROBE_COLORS)}


def _probe_colors(image):
    counts = image.getcolors(image.width * image.height)
    palette = _display_colors(image.info.get("icc_profile"))
    return [name for name, expected in palette.items()
            if any(count >= 150 and all(abs(a - b) <= 5 for a, b in zip(rgb, expected))
                   for count, rgb in counts)]


def synchronized_frames(jam, mode):
    """Sample real terminal images while an independent PTY program holds output."""
    ui, root = jam.ui, jam.profile.repo
    path = root / "render-probe.json"
    probe = Path(__file__).with_name("render_probe.py")
    jam.terminal()
    ui.type(shlex.join([sys.executable, str(probe), path.name, mode]))
    ui.key("ENTER")
    wait(path.exists, "synchronized output program startup")
    take_picture, _ = surface_sampler(ui, "Terminal", "terminal", 0)

    def capture():
        start = time.monotonic_ns()
        png = take_picture()
        end = time.monotonic_ns()
        image = Image.open(io.BytesIO(png)).convert("RGB")
        return dict(start=start, end=end, colors=_probe_colors(image)), png

    def initial():
        sample, png = capture()
        if "before" in sample["colors"]:
            (root / "visual-sync-before.png").write_bytes(png)
            return True
        return False

    wait(initial, "initial frame appears in native terminal pixels", timeout=10)
    path.with_suffix(".go").touch()
    wait(lambda: json.loads(path.read_text())["phase"] == "holding",
         "the foreground process has emitted a synchronized partial frame", timeout=5)
    samples = []
    final_color = "after" if mode == "complete" else "partial"

    def finished():
        sample, png = capture()
        samples.append(sample)
        state = json.loads(path.read_text())
        if state["phase"] != "finished" or final_color not in sample["colors"]:
            return False
        (root / "visual-sync-after.png").write_bytes(png)
        return state["intervals"]

    intervals = wait(finished, "completed redraw appears in native pixels", timeout=12)
    inside = [s for s in samples if any(start <= s["start"] <= s["end"] <= end
                                       for start, end in intervals)]
    (root / "visual-sync-timing.json").write_text(json.dumps({
        "mode": mode, "intervals": intervals, "samples": samples,
    }, indent=2))
    assert inside, "No native screenshot was captured entirely within the synchronized update"
    assert all("partial" not in sample["colors"] for sample in inside), (
        "A partial synchronized frame was presented"
    )
    assert any(set(sample["colors"]) & {"before", "after"} for sample in inside)
    ui.type("exit")
    ui.key("ENTER")
    wait(path.with_suffix(".exited").exists, "render program leaves the terminal")


def cursor_change(reference, frame, platform):
    """Return the bounds of visible changes on the terminal surface."""
    assert frame.size == reference.size, "Terminal size changed during cursor sampling"
    delta = ImageChops.difference(reference, frame)
    if platform == "macos":
        # WindowServer can vary the pane edges by two levels per channel
        # between captures. The observed cursor contrast reaches 31 levels.
        delta = delta.point(lambda value: value if value > 2 else 0)
    return delta.getbbox()


def cursor_frames(jam):
    """Compare terminal surfaces while the foreground program changes only its cursor."""
    ui, root = jam.ui, jam.profile.repo
    path = root / "render-probe.json"
    probe = Path(__file__).with_name("render_probe.py")
    jam.terminal()
    ui.type(shlex.join([sys.executable, str(probe), path.name, "cursor"]))
    ui.key("ENTER")
    take_picture, _ = surface_sampler(ui, "Terminal", "terminal", 0)

    def observe():
        png = take_picture()
        return Image.open(io.BytesIO(png)).convert("RGB")

    def stable(image):
        until = time.monotonic() + 1.2
        while True:
            current = observe()
            changed = cursor_change(image, current, ui.platform)
            if changed:
                current.save(root / "visual-cursor-unexpected.png")
                raise AssertionError(f"A hidden or steady cursor was redrawn visibly at {changed}")
            if time.monotonic() >= until:
                return

    def advance(phase):
        path.with_suffix("." + phase).touch()
        wait(lambda: json.loads(path.read_text())["phase"] == phase,
             f"the foreground terminal program emits the {phase} cursor state")

    def blank_frame():
        image = observe()
        # Observe the probe's alternate screen before taking the reference.
        if "before" in _probe_colors(image):
            return image
        return None

    wait(path.exists, "cursor probe starts")
    hidden = wait(blank_frame, "native alternate screen with concealed cursor")
    hidden.save(root / "visual-cursor-hidden.png")
    stable(hidden)
    advance("steady")

    def painted_cursor():
        image = observe()
        return image if cursor_change(hidden, image, ui.platform) else None

    steady = wait(painted_cursor, "visible steady cursor pixels")
    x1, y1, x2, y2 = cursor_change(hidden, steady, ui.platform)
    assert 0 < x2 - x1 <= 40 and 0 < y2 - y1 <= 65, "Changed pixels extend outside one cursor cell"
    steady.save(root / "visual-cursor-steady.png")
    stable(steady)
    advance("blink")
    wait(lambda: cursor_change(hidden, observe(), ui.platform) is None,
         "blinking cursor leaves the hidden reference pixels", timeout=5)
    blink_on = wait(painted_cursor, "blinking cursor reappears", timeout=5)
    blink_on.save(root / "visual-cursor-blink.png")
    assert cursor_change(steady, blink_on, ui.platform) is None, (
        "Blinking cursor did not return to the steady cursor pixels")
    advance("concealed")
    wait(lambda: cursor_change(hidden, observe(), ui.platform) is None,
         "explicitly hidden cursor returns to the same pixels", timeout=5)
    stable(hidden)
    ui.type("exit")
    ui.key("ENTER")
    wait(path.with_suffix(".exited").exists, "cursor probe leaves the terminal")
