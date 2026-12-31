"""Visibility assertions must reject hidden menus and read live text interfaces."""

from unittest.mock import Mock, PropertyMock

from lxml import etree
import pytest
from selenium.common.exceptions import StaleElementReferenceException, WebDriverException

from jam_e2e.driver import Desktop
from jam_e2e.steps import execute


def test_sidebar_restoration_waits_for_the_workspace_control_after_toggle_changes():
    ui = Desktop("macos", None, None, None)
    ui.hidden_sidebar = True
    ui.click = Mock()
    ui.session = Mock(page_source="""
        <AXWindow><AXButton label="Hide Sidebar" width="44" height="40"/>
        <AXStaticText value="MACHINES" width="60" height="14"/></AXWindow>""")
    button = Mock(rect={"x": 224, "y": 84, "width": 28, "height": 28})
    ui._find_element = Mock(side_effect=[None, button, button])
    ui.session.target_ready.side_effect = [False, True]
    ui.restore_sidebar()
    ui.click.assert_called_once_with("Show Sidebar", "button")
    assert ui.session.target_ready.call_count == 2
    assert not ui.hidden_sidebar


def test_enabled_step_uses_its_deadline_for_appearance_and_readiness(monkeypatch):
    elapsed = 0

    def advance(_seconds):
        nonlocal elapsed
        elapsed += 5

    clock = Mock()
    clock.monotonic.side_effect = lambda: elapsed
    clock.sleep.side_effect = advance
    monkeypatch.setattr("jam_e2e.driver.time", clock)
    ui = Desktop("macos", "unused", Mock(), Mock())
    target = Mock()
    target.is_displayed.return_value = True
    target.is_enabled.side_effect = lambda: elapsed >= 35
    ui.session = Mock()
    ui.session.lookup.return_value = ui.session
    ui.session.find_elements.side_effect = lambda *_: [target] if elapsed >= 25 else []
    execute(Mock(ui=ui), ("enabled", "Recover and Reconnect", "button", 90), {})
    assert elapsed == 35
    target.click.assert_not_called()


def test_hidden_mac_menu_titles_cannot_satisfy_visible_assertions():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock(
        page_source="""<Application>
      <MenuItem title="Upgrade and Restart" width="0" height="0"/>
      <StaticText value="Currently running" width="100" height="14"/>
      <MenuItem title="Open Release Notes" width="140" height="20"/>
      <AXTouchBar width="685" height="30">
        <AXButton title="Cancel" width="147" height="32"/>
      </AXTouchBar>
    </Application>"""
    )
    ui.session.find_elements.return_value = []
    assert ui.has("Currently running")
    assert ui.has("Open Release Notes")
    assert not ui.has("Upgrade and Restart")
    assert not ui.has("Cancel")


def test_macos_replaces_an_incomplete_snapshot_before_returning_a_target():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    tree = PropertyMock(side_effect=[
        StaleElementReferenceException("The accessibility tree changed"),
        '<AXApplication><AXTextField title="Branch name"/></AXApplication>',
    ])
    type(ui.session).page_source = tree
    assert "Branch name" in ui.tree()
    assert tree.call_count == 2
    ui.session.click.assert_not_called()


def test_atspi_visible_text_is_read_through_the_text_interface():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock(
        page_source="""<application>
      <text name="Terminal" states="VISIBLE, SHOWING"/>
      <menu_item name="Hidden command" states="VISIBLE"/>
    </application>"""
    )
    visible = Mock(text="actual terminal 日本語")
    visible.is_displayed.return_value = True
    hidden = Mock(text="hidden editor text")
    hidden.is_displayed.return_value = False
    ui.session.find_elements.return_value = [visible, hidden]
    text = ui.texts()
    assert "actual terminal 日本語" in text
    assert "Hidden command" not in text
    assert "hidden editor text" not in text


def test_linux_live_text_query_restarts_the_observation_if_a_widget_disappears():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock()
    type(ui.session).page_source = PropertyMock(side_effect=[
        '<application><label name="Connecting" states="SHOWING"/></application>',
        '<application><label name="Connected" states="SHOWING"/></application>',
    ])
    terminal = Mock(text="shell ready")
    terminal.is_displayed.return_value = True
    ui.session.lookup.return_value = ui.session
    ui.session.find_elements.side_effect = [
        WebDriverException(
            "atspi_error: No such interface org.a11y.atspi.Accessible on /dev/jam/a11y/1"
        ),
        [terminal],
    ]

    text = ui.texts()
    assert "Connected" in text and "shell ready" in text
    assert "Connecting" not in text


def test_machine_removal_rechecks_the_desktop_and_registry(tmp_path):
    profile = Mock(root=tmp_path)
    (tmp_path / "fixture-ids.json").write_text('{"remote": "removed-id"}')
    profile.call.return_value = []
    ui = Desktop("linux", "unused", Mock(), profile)
    ui.session = Mock()
    row = Mock()
    row.is_displayed.return_value = True
    ui.session.find_elements.side_effect = [
        WebDriverException("atspi_error: No such interface org.a11y.atspi.Accessible on /dev/jam/a11y/1"),
        [row],
        [],
    ]

    execute(Mock(ui=ui, profile=profile), ("machine_absent", "Fixture"), {})
    assert ui.session.find_elements.call_count == 3
    profile.call.assert_called_once_with("remote", "list")


def test_linux_rechecks_tab_paths_after_a_stale_viewport_lookup():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock()
    type(ui.session).page_source = PropertyMock(side_effect=[
        f'<application><scroll_pane path="{path}" states="SHOWING">'
        f'<push_button path="{path} 1" name="Tab 1"/></scroll_pane></application>'
        for path in ("0", "2")
    ])
    tab = Mock(rect={"x": 30, "y": 45, "width": 60, "height": 24})
    scroller = Mock(rect={"x": 20, "y": 30, "width": 200, "height": 100})
    ui.session.find_element.side_effect = [
        WebDriverException("atspi_error: Object does not exist at path /dev/jam/a11y/1"),
        tab, scroller,
    ]
    ui.element = Mock(return_value=tab)
    ui._click_element = Mock()

    ui.click("Tab 1", "button")

    paths = [call.args[1] for call in ui.session.find_element.call_args_list]
    assert paths == ["//*[@path='0 1']", "//*[@path='2 1']", "//*[@path='2']"]
    ui._click_element.assert_called_once_with(tab)


def test_linux_reveals_a_clipped_button_before_the_pointer_click(monkeypatch):
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock(page_source="""<application><scroll_pane path="0" states="SHOWING">
        <push_button path="0 1" name="Recover" states="SHOWING"/></scroll_pane></application>""")
    scroller = Mock(rect={"x": 20, "y": 30, "width": 200, "height": 100})
    button = Mock(rect={"x": 30, "y": 125, "width": 60, "height": 24})
    button.is_displayed.return_value = True
    ui.session.find_element.side_effect = [button, scroller]
    ui.element = Mock(return_value=button)
    ui._click_element = Mock()
    wheel = Mock()
    # A wheel step can move the field past the viewport. The next step
    # must reverse direction before the driver can click the control.
    positions = iter([8, 80])
    wheel.perform.side_effect = lambda: button.rect.update(y=next(positions))
    monkeypatch.setattr("jam_e2e.driver.ActionBuilder", lambda session: wheel)

    ui.click("Recover", "button")

    down, up = [step.args for step in wheel.wheel_action.scroll.call_args_list]
    assert down[:3] == up[:3] == (120, 80, 0)
    assert down[3] > 0 > up[3]
    ui._click_element.assert_called_once_with(button)
    assert ui.observations[-1]["action"] == "reveal_button"


def test_adjacent_text_does_not_make_a_semantic_control_ambiguous():
    ui = Desktop("macos", "unused", Mock(), Mock())
    root = etree.fromstring(
        b'<Application><AXButton label="Tab 1"/>'
        b'<AXStaticText value="Tab 1"/>'
        b'</Application>'
    )
    button, label = Mock(), Mock()
    button.is_displayed.return_value = label.is_displayed.return_value = True
    nodes = dict(zip(root[:2], (button, label)))
    ui.session = Mock()
    ui.session.lookup.return_value = ui.session
    ui.session.find_elements.side_effect = lambda _by, query: [
        nodes[node] for node in root.xpath(query)
    ]
    assert ui.element("Tab 1") is button
    root.remove(root[0])
    assert ui.element("Tab 1") is label


def test_remote_row_click_waits_for_selection_to_be_available():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.session = Mock()
    ui._click_element = Mock()
    connecting, connected = Mock(), Mock()
    connecting.is_displayed.return_value = connected.is_displayed.return_value = True
    states = iter([("sensitive, showing, visible", connecting),
                   ("selectable, sensitive, showing, visible", connected)])

    def observe(_by, query):
        if "dialog" in query or "@value=" in query:
            return []
        flags, item = next(states)
        root = etree.fromstring(f'<application><list_item name="Remote project" states="{flags}"/></application>')
        return [item for _ in root.xpath(query)]

    ui.session.find_elements.side_effect = observe
    ui.click("Remote project", "row")
    ui._click_element.assert_called_once_with(connected)


def test_machine_selector_distinguishes_workspace_names_and_connection_status():
    ui = Desktop("macos", "unused", Mock(), Mock())
    root = etree.fromstring(b'''<Application>
      <AXOutline>
        <AXCell label="Fixture"/>
        <AXCell label="Fixture"/>
      </AXOutline>
      <AXScrollArea>
        <AXActivityIndicator label="Fixture, Retrying soon"/>
      </AXScrollArea>
    </Application>''')
    row = Mock()
    row.is_displayed.return_value = True
    ui.session = Mock(page_source=etree.tostring(root, encoding="unicode"))
    ui.session.lookup.return_value = ui.session
    ui.session.find_elements.side_effect = lambda _by, query: [row for _ in root.xpath(query)]
    assert ui.element("Fixture", "machine") is row


def test_modal_close_does_not_select_the_background_pane_close_button():
    ui = Desktop("macos", "unused", Mock(), Mock())
    root = etree.fromstring(b'''<Application><AXWindow>
      <AXButton label="Close"/>
      <AXSheet><AXButton title="Close"/></AXSheet>
    </AXWindow></Application>''')
    background, confirmation = Mock(), Mock()
    background.is_displayed.return_value = confirmation.is_displayed.return_value = True
    nodes = {root[0][0]: background, root[0][1][0]: confirmation}
    ui.session = Mock()
    ui.session.lookup.return_value = ui.session
    ui.session.find_elements.side_effect = lambda _by, query: [nodes[node] for node in root.xpath(query)]
    assert ui.element("Close", "button") is confirmation


def test_mac_text_reads_the_full_payload_beyond_the_snapshot_limit():
    ui = Desktop("macos", "unused", Mock(), Mock())
    text = "prefix" + " " * 600 + "actual updated output"
    ui.session = Mock(page_source=f'<AXWindow><AXTextArea width="760" height="300" value="{text}"/></AXWindow>')
    assert ui.has("actual updated output")


def test_mac_replaced_text_view_is_observed_again_without_replaying_input():
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    reads = PropertyMock(side_effect=[
        StaleElementReferenceException("The accessibility tree changed"),
        '<AXWindow><AXTextArea width="100" height="40" value="fresh terminal after restart"/></AXWindow>',
    ])
    type(ui.session).page_source = reads
    ui.expect("fresh terminal after restart")
    assert reads.call_count == 2
    ui.session.click.assert_not_called()
    ui.session.execute.assert_not_called()


@pytest.mark.parametrize("message", [
    "The application under test is not running",
    "Multiple matching processes",
])
def test_mac_text_observation_does_not_hide_other_invalid_states(message):
    ui = Desktop("macos", "unused", Mock(), Mock())
    ui.session = Mock()
    reads = PropertyMock(side_effect=WebDriverException(message))
    type(ui.session).page_source = reads
    with pytest.raises(WebDriverException, match=message):
        ui.expect("unavailable text")
    reads.assert_called_once()
