"""Reopen saved inspection facts with fresh SSH connections held at the transport."""
import pytest

from jam_e2e.cases import Case
from jam_e2e.driver import wait


@pytest.fixture
def case():
    return Case("LINUX-INSPECTION", "Saved machine inspection", (), fixture="remote-connected")


def test_saved_inspection_and_action_revalidation(jam):
    ui = jam.ui
    # A connection transition invalidates saved facts. Inspect an established session.
    jam.remote_shell()

    def details():
        ui.context("Fixture", "machine")
        ui.click("Server Details…", "menu")

    details()
    ui.element("Connect", "button", enabled=True, timeout=60)
    ui.click("Cancel", "button")
    wait(lambda: "Server Details" not in ui.texts(), "inspection closed")
    config = jam.profile.home / ".ssh/config"
    original = config.read_text()
    # Existing sessions stay alive. An attempt to establish a new connection
    # cannot return facts, so cached display and authoritative apply are distinct.
    config.write_text("Host jam-fixture\n  ProxyCommand /usr/bin/sleep 5\n" + original)
    try:
        details()
        ui.element("Connect", "button", enabled=True, timeout=3)
        assert "Inspecting machine" not in ui.texts()
        ui.click("Connect", "button")
        ui.element("Retry", "button", timeout=30)
        assert "SSH inspection or server action failed" in ui.texts()
    finally:
        config.write_text(original)
    ui.click("Retry", "button")
    ui.element("Connect", "button", enabled=True, timeout=60)
