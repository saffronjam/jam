"""Measure cursor visibility independently of small WindowServer color fluctuations."""

import pytest
from PIL import Image

from jam_e2e.visual import cursor_change


def test_window_edge_variation_does_not_hide_or_enlarge_a_cursor():
    hidden = Image.new("RGB", (240, 180), (248, 250, 255))
    frame = hidden.copy()
    frame.putpixel((0, 0), (246, 248, 253))
    frame.putpixel((239, 179), (248, 249, 255))
    assert cursor_change(hidden, frame, "macos") is None
    assert cursor_change(hidden, frame, "linux") == (0, 0, 240, 180)

    cell = (72, 133, 80, 152)
    frame.paste((217, 226, 246), cell)
    assert cursor_change(hidden, frame, "macos") == cell
    assert cursor_change(frame, hidden, "macos") == cell
    frame.putpixel((2, 0), (248, 250, 252))
    assert cursor_change(hidden, frame, "macos") == (2, 0, 80, 152)


def test_cursor_comparison_rejects_a_resized_terminal():
    with pytest.raises(AssertionError, match="size changed"):
        cursor_change(Image.new("RGB", (80, 60)), Image.new("RGB", (81, 60)), "macos")
