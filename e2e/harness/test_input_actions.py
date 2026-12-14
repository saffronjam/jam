"""Observation can retry. Each physical action must be dispatched only once."""

from unittest.mock import Mock, PropertyMock, call

import pytest
from selenium.common.exceptions import StaleElementReferenceException
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.remote.webelement import WebElement

from jam_e2e.driver import Desktop


def test_keyboard_input_has_no_pointer_pause_ticks():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.type("x")
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert len(actions) == 1 and actions[0]["type"] == "key"
    assert actions[0]["actions"] == [
        {"type": "keyDown", "value": "x"},
        {"type": "keyUp", "value": "x"},
    ]
    ui.chord("ctrl+shift+p")
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert len(actions) == 1 and actions[0]["type"] == "key"
    assert [event["type"] for event in actions[0]["actions"]] == ["keyDown"] * 3 + ["keyUp"] * 3


@pytest.mark.parametrize(("platform", "chord", "modifier", "key"), [
    ("macos", "cmd+down", Keys.COMMAND, Keys.DOWN),
    ("macos", "cmd+up", Keys.COMMAND, Keys.UP),
    ("linux", "ctrl+end", Keys.CONTROL, Keys.END),
    ("linux", "ctrl+home", Keys.CONTROL, Keys.HOME),
])
def test_source_navigation_sends_one_named_key(platform, chord, modifier, key):
    ui = Desktop(platform, "unused", Mock(), Mock())
    ui.session = Mock()
    ui.chord(chord)
    [keyboard] = ui.session.execute.call_args.args[1]["actions"]
    assert keyboard["actions"] == [
        {"type": "keyDown", "value": modifier}, {"type": "keyDown", "value": key},
        {"type": "keyUp", "value": key}, {"type": "keyUp", "value": modifier},
    ]


def test_native_dialog_keys_use_the_explicit_desktop_stream():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.dialog_active = True
    ui.type("fixture-password")
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert len(actions) == 1 and actions[0]["type"] == "key"
    assert actions[0]["id"] == "desktop-keyboard"
    ui.key("ESCAPE")
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert actions[0]["id"] == "desktop-keyboard"


def test_layout_punctuation_reaches_the_native_keyboard_as_a_single_stream():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.type("[x")
    events = ui.session.execute.call_args.args[1]["actions"][0]["actions"]
    assert [(event["type"], event["value"]) for event in events] == [
        ("keyDown", "["), ("keyUp", "["), ("keyDown", "x"), ("keyUp", "x"),
    ]


def test_linux_drag_starts_with_a_pointer_move_without_keyboard_ticks():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.element = lambda name, role=None: WebElement(ui.session, name)
    ui.session.execute.return_value = {"value": {"x": 0, "y": 0, "width": 80, "height": 30}}
    ui.drag("source", "destination")
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert len(actions) == 1 and actions[0]["type"] == "pointer"
    assert actions[0]["actions"][0]["type"] == "pointerMove"
    assert actions[0]["actions"][0]["origin"] == "viewport"
    assert (actions[0]["actions"][0]["x"], actions[0]["actions"][0]["y"]) == (40, 15)
    assert actions[0]["actions"][-1]["type"] == "pointerUp"


def test_linux_click_injects_pointer_input_at_accessible_center():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock(page_source='<application><push_button name="Increment"/></application>')
    target = Mock(rect={"x": 10, "y": 20, "width": 80, "height": 30})
    ui.element = Mock(return_value=target)
    ui.click("Increment", "button")
    target.click.assert_not_called()
    actions = ui.session.execute.call_args.args[1]["actions"]
    assert len(actions) == 1 and actions[0]["type"] == "pointer"
    move, down, up = actions[0]["actions"]
    assert (move["origin"], move["x"], move["y"]) == ("viewport", 50, 35)
    assert down["type"] == "pointerDown" and up["type"] == "pointerUp"


def test_observed_macos_process_uses_desktop_input_after_reading_element_bounds():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.observed_process = 12345
    ui.activate_owned_client = Mock()
    target = Mock(rect={"x": 10, "y": 20, "width": 80, "height": 30})
    ui.element = Mock(return_value=target)
    ui.click("Probe text", "field")
    ui.type("after-native-prompt")
    target.click.assert_not_called()
    ui.session.click.assert_called_once_with(50, 35, 0)
    ui.session.execute.assert_called_once()
    assert ui.session.execute.call_args.args[1]["actions"][0]["id"] == "desktop-keyboard"


def test_disabled_item_can_be_replaced_during_its_state_read():
    ui = Desktop("macos", "unused", Mock(), Mock())
    retired, current = Mock(), Mock()
    retired.is_enabled.side_effect = StaleElementReferenceException("menu refreshed")
    current.is_enabled.return_value = False
    ui._find_element = Mock(side_effect=[retired, current])

    assert ui.element("Restart Server…", "menu", enabled=False) is current


def test_macos_menu_uses_enabled_target_bounds_and_one_desktop_click():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.activate_owned_client = Mock()
    target = Mock(rect={"x": 110, "y": 588, "width": 140, "height": 22})
    target.is_enabled.return_value = True
    ui._find_element = Mock(return_value=target)
    ui.click("Reconnect", "menu")
    target.click.assert_not_called()
    target.is_enabled.assert_called_once_with()
    ui.session.click.assert_called_once_with(180, 599)


def test_macos_menu_refresh_between_enabled_check_and_bounds_sends_one_click():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.activate_owned_client = Mock()
    replaced = Mock()
    replaced.is_enabled.return_value = True
    type(replaced).rect = PropertyMock(side_effect=StaleElementReferenceException("Reconnect replaced"))
    current = Mock(rect={"x": 152, "y": 598, "width": 153, "height": 26})
    current.is_enabled.return_value = True
    ui._find_element = Mock(side_effect=[replaced, current])

    ui.click("Reconnect", "menu")

    assert ui._find_element.call_args_list == [call("Reconnect", "menu", None)] * 2
    current.is_enabled.assert_called_once_with()
    ui.session.click.assert_called_once_with(228.5, 611)


def test_macos_menu_click_is_not_replayed_after_dispatch():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.activate_owned_client = Mock()
    target = Mock(rect={"x": 132, "y": 598, "width": 153, "height": 26})
    target.is_enabled.return_value = True
    ui._find_element = Mock(return_value=target)
    ui.session.click.side_effect = StaleElementReferenceException("menu closed during click")

    with pytest.raises(StaleElementReferenceException, match="menu closed during click"):
        ui.click("Reconnect", "menu")

    ui.session.click.assert_called_once()


def test_native_terminal_focus_does_not_require_an_enabled_command_control():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    terminal = Mock(rect={"x": 20, "y": 45, "width": 120, "height": 50})
    terminal.is_enabled.return_value = False
    ui.element = Mock(return_value=terminal)
    ui.click("Terminal", "terminal", index=0)
    ui.session.click.assert_called_once_with(80, 70, 0)
    terminal.is_enabled.assert_not_called()


def test_empty_field_input_deletes_the_selection_without_an_empty_action_request():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock(page_source="<Application/>")
    field = Mock(rect={"x": 0, "y": 0, "width": 60, "height": 20})
    field.get_attribute.return_value = ""
    ui.element = Mock(return_value=field)
    ui.fill("Shortcut", "")
    calls = ui.session.execute.call_args_list
    assert len(calls) == 2
    last = calls[-1].args[1]["actions"][0]["actions"]
    assert last == [
        {"type": "keyDown", "value": "\ue003"},
        {"type": "keyUp", "value": "\ue003"},
    ]


def test_macos_waits_for_the_field_before_typing_and_observes_its_value_before_submit():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock(page_source="<Application/>")
    field = Mock(rect={"x": 0, "y": 0, "width": 60, "height": 20})
    ui.element = Mock(return_value=field)
    ui.session.attach_mock(field, "field")
    field.get_attribute.side_effect = ["", "New Tab"]
    ui.fill("Search", "New Tab")
    actions = [c[0] for c in ui.session.mock_calls]
    assert actions == ["click", "wait_for_field", "execute", "execute", "execute",
                       "field.get_attribute", "field.get_attribute"]


def test_macos_drag_uses_native_gesture_with_accessible_coordinates():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    source = Mock(rect={"x": 10, "y": 20, "width": 80, "height": 30})
    target = Mock(rect={"x": 100, "y": 20, "width": 100, "height": 30})
    ui.element = Mock(side_effect=[source, target])
    ui.drag("source", "target", target_x=0.75, target_y=0.25)
    ui.session.drag.assert_called_once_with(50, 35, 175, 27.5, hold=.6)
    ui.session.execute.assert_not_called()


def test_secondary_display_drag_has_explicit_viewport_coordinates_and_no_pause_items():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    ui.display_origin = {"x": 1920, "y": 0}
    ui.window_rect = Mock(return_value={"x": 1940, "y": 40, "width": 600, "height": 400})
    ui._window_drag(2240, 52, 2340, 52)
    ui.session.drag.assert_called_once_with(2240, 52, 2340, 52)


def test_retina_position_waits_for_the_window_before_resizing():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.display_origin = {"x": 1920, "y": 0}
    initial = {"x": 1940, "y": 40, "width": 600, "height": 272}
    target = dict(initial, x=2040)
    ui.session = Mock()
    ui.window_rect = Mock(side_effect=[initial, dict(initial, x=2029), target])
    ui._move_window(2040, 40)
    ui.session.position_window.assert_called_once_with(2040, 40)
    assert ui.window_rect.call_count == 3


def test_macos_waits_for_the_visible_button_before_dispatching_a_single_click():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    first = Mock(rect={"x": 130, "y": 625, "width": 140, "height": 22})
    ready = Mock(rect={"x": 130, "y": 600, "width": 140, "height": 22})
    ui._find_element = Mock(side_effect=[first, ready])
    ui.session.target_ready.side_effect = [False, True]
    ready.dismissed.side_effect = [False, True]
    ui.click("Save", "button")
    assert ready.dismissed.call_count == 2
    ui.session.click.assert_called_once_with(200, 611)


def test_source_navigation_waits_for_focus_before_sending_keys():
    from jam_e2e.previews import scroll_source_to

    ui = Mock(platform="macos")
    ui.has.side_effect = [False, True]
    scroll_source_to(ui, "Later source marker", "down")
    ui._click_element.assert_called_once_with(ui.element.return_value)
    ui.assert_has_calls([
        call._click_element(ui.element.return_value),
        call.session.wait_for_text_area("File source"),
        call.has("Later source marker"),
        call.chord("cmd+down"),
    ])


@pytest.mark.parametrize(("step", "send"), [
    ("probe_key", call.ui.type("x")),
    ("type_terminal", call.ui.type("x")),
    ("type_shell_command", call.ui.type_shell_command("x")),
    ("run_focused", call.run_focused("x")),
])
def test_macos_waits_for_terminal_focus_without_sending_input_twice(step, send):
    from jam_e2e.steps import execute

    jam = Mock()
    jam.ui.platform = "macos"
    execute(jam, (step, "x"), {})
    assert jam.mock_calls == [call.ui.session.wait_for_text_area("Terminal"), send]


def test_macos_window_resize_sets_one_native_frame_without_repeated_edge_drags():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    start = dict(x=0, y=31, width=1024, height=674)
    destination = dict(x=20, y=31, width=1000, height=660)
    ui.window_rect = Mock(side_effect=[start, destination, destination, destination])
    ui.resize(1000, 660)
    ui.session.size_window.assert_called_once_with(1000, 660)
    ui.session.drag.assert_not_called()


def test_mac_menu_references_repeated_in_the_tree_resolve_to_one_native_control():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    item, other = Mock(), Mock()
    ui.session.lookup.return_value.find_elements.side_effect = [[], [item, item], []]
    assert ui._find_element("Skip This Version", "menu", None) is item
    ui.session.lookup.return_value.find_elements.side_effect = [[], [item, other], []]
    with pytest.raises(AssertionError, match="Ambiguous"):
        ui._find_element("Skip This Version", "menu", None)


def test_macos_waits_for_the_filtered_enabled_palette_row_before_return():
    from jam_e2e.screens import Jam

    ui = Mock(platform="macos")
    ui.tree.side_effect = [
        '<AXWindow><AXButton label="New Tab" enabled="1"/></AXWindow>',
        '<AXWindow><AXSheet><AXScrollArea><AXButton label="New Tab, ctrl+shift+t" enabled="0"/></AXScrollArea></AXSheet></AXWindow>',
        '<AXWindow><AXSheet><AXScrollArea><AXButton label="New Tab, ctrl+shift+t" enabled="1"/></AXScrollArea></AXSheet></AXWindow>',
    ]
    Jam(ui, Mock()).command("New Tab")
    assert ui.tree.call_count == 3
    ui.key.assert_called_once_with("ENTER")
