import io
from types import SimpleNamespace
from unittest.mock import Mock

import pytest
from PIL import Image

from jam_e2e.clipboard import image_fixture, verify_image
from jam_e2e.steps import execute


@pytest.mark.parametrize("pixels, accepted", [
    ((70, 253, 255), True),    # playing
    ((42, 152, 153), True),    # the same frame at 60% brightness
    ((249, 52, 255), False),   # first frame
    ((149, 31, 153), False),   # dimmed first frame
    ((42, 110, 153), False),   # different hue
])
def test_movie_frame_requires_cyan_even_when_dimmed(tmp_path, monkeypatch, pixels, accepted):
    image = io.BytesIO()
    Image.new("RGB", (180, 120), pixels).save(image, format="PNG")
    ui = Mock(platform="macos")
    ui.session.get_screenshot_as_png.return_value = image.getvalue()
    jam = SimpleNamespace(ui=ui, profile=SimpleNamespace(repo=tmp_path))

    def once(check, description, timeout):
        frame = check()
        assert frame, description
        return frame

    monkeypatch.setattr("jam_e2e.previews.wait", once)
    if accepted:
        execute(jam, ("movie_frame", "cyan"), {})
        assert (tmp_path / "preview-frame-cyan.png").read_bytes() == image.getvalue()
    else:
        with pytest.raises(AssertionError, match="cyan preview frame"):
            execute(jam, ("movie_frame", "cyan"), {})
    if pixels == (42, 152, 153):
        with pytest.raises(AssertionError, match="cyan preview frame"):
            execute(jam, ("preview_pixels", "cyan"), {})


@pytest.mark.parametrize("kind", ["png", "tiff"])
def test_local_image_receipt_checks_exact_payload_and_private_file(tmp_path, kind):
    temporary = tmp_path / "tmp"
    directory = temporary / "jam-clipboard-123"
    directory.mkdir(parents=True)
    image = directory / "image.png"
    profile = SimpleNamespace(repo=tmp_path, temporary=temporary)
    payload, _ = image_fixture(kind)
    with Image.open(io.BytesIO(payload)) as original:
        if kind == "png":
            image.write_bytes(payload)
        else:
            original.save(image, format="PNG")
    image.chmod(0o600)
    (tmp_path / "image-path.txt").write_text(f"{image}\nqueued-after-image\n")
    verify_image(profile, kind)
    image.chmod(0o644)
    with pytest.raises(AssertionError):
        verify_image(profile, kind)
