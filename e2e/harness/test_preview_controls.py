"""Verify visible preview controls and results without dispatching duplicate input."""

import io
from unittest.mock import Mock, PropertyMock, call

import pytest
from PIL import Image

from jam_e2e import previews
from jam_e2e.driver import wait


@pytest.mark.parametrize("highlight", [True, False])
def test_webkit_click_requires_a_visible_hover(monkeypatch, highlight):
    def png(tone):
        image = Image.new("L", (22, 22), tone)
        image.putpixel((11, 11), 0)
        stream = io.BytesIO()
        image.save(stream, format="PNG")
        return stream.getvalue()

    ui = Mock(platform="macos")
    button = ui.element.return_value
    button.rect = dict(x=90, y=300, width=22, height=22)
    normal, hovered = png(240), png(220)
    frame = PropertyMock(return_value=normal)
    type(button).screenshot_as_png = frame

    def move(x, y):
        if highlight and (x, y) == (101, 311):
            frame.return_value = hovered

    ui.hover.side_effect = move
    monkeypatch.setattr(previews, "wait", lambda check, label: wait(check, label, timeout=0))
    if highlight:
        previews.click_web_button(ui, "Next page")
        ui.session.click.assert_called_once_with(101, 311)
    else:
        with pytest.raises(AssertionError, match="pointer highlights Next page"):
            previews.click_web_button(ui, "Next page")
        ui.session.click.assert_not_called()
    assert ui.hover.call_args_list == [call(101, 289), call(101, 311)]
    ui.element.assert_called_with("Next page", "button", enabled=True)


def test_macos_integrations_includes_html(monkeypatch):
    ui = Mock(platform="macos")
    monkeypatch.setattr(previews, "wait", lambda check, label: wait(check, label, timeout=0))
    available = '<AXImage label="Available" width="11" height="11"/>'
    ui.tree.return_value = f"<AXSheet>{available * 8}</AXSheet>"
    with pytest.raises(AssertionError, match="all preview integrations"):
        previews.check_integrations(ui, "Available")
    ui.tree.return_value = f"<AXSheet>{available * 9}</AXSheet>"
    previews.check_integrations(ui, "Available")
