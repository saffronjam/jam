"""A disconnected native driver must fail once instead of replaying HTTP commands."""

import json
import socket
import threading
from http.server import BaseHTTPRequestHandler
from types import SimpleNamespace
from unittest.mock import Mock

import pytest
from selenium.common.exceptions import WebDriverException
from urllib3.exceptions import ProtocolError

from fixtures.services import LoopbackHTTPServer
from jam_e2e.driver import Desktop


@pytest.mark.parametrize("error", [
    WebDriverException("atspi_error: No such interface org.a11y.atspi.Accessible on object /dev/jam/a11y/1"),
    WebDriverException("atspi_error: Object does not exist at path /dev/jam/a11y/1"),
    WebDriverException("atspi_error: The application no longer exists (0)"),
    WebDriverException("", stacktrace=["in locator", "in Accessible_getitem", "IndexError"]),
])
def test_linux_snapshot_survives_disappearing_accessible(error):
    class Session:
        reads = 0

        @property
        def page_source(self):
            self.reads += 1
            if self.reads == 1:
                raise error
            return "<application/>"

    desktop = Desktop.__new__(Desktop)
    desktop.platform = "linux"
    desktop.session = Session()
    assert desktop.tree() == "<application/>"
    assert desktop.session.reads == 2


@pytest.mark.parametrize("attach_existing", [False, True], ids=["normal", "automation-only"])
def test_disconnected_source_request_is_not_retried(tmp_path, attach_existing, monkeypatch):
    # Reverse lookups can open a macOS local network permission dialog
    # over the next native probe, even for a loopback-only HTTP server.
    monkeypatch.setattr(socket, "getfqdn", Mock(side_effect=AssertionError("unexpected reverse DNS")))
    requests = []
    launches = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if self.path == "/session":
                launches.append(json.loads(body)["capabilities"]["alwaysMatch"])
            self.reply(
                {"sessionId": "native-session", "capabilities": {"platformName": "linux"}}
                if self.path == "/session"
                else None
            )

        def do_DELETE(self):
            self.reply(None)

        def do_GET(self):
            requests.append(self.path)
            self.connection.shutdown(socket.SHUT_RDWR)
            self.connection.close()

        def reply(self, value):
            data = json.dumps({"value": value}).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    app = tmp_path / "Jam"
    with LoopbackHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        ui = Desktop(
            "linux",
            f"http://127.0.0.1:{server.server_port}",
            app,
            SimpleNamespace(root=tmp_path, repo=tmp_path, env={"KWIN_PID": "1"}),
        )
        try:
            ui.launch(linux_pid=123 if attach_existing else None)
            assert len(launches) == 1
            if attach_existing:
                assert launches[0]["appium:app"] == "123"
            else:
                assert launches[0]["appium:app"].startswith(str(app) + " --directory ")
            with pytest.raises(ProtocolError):
                ui.tree()
            assert requests == ["/session/native-session/source"]
        finally:
            ui.attached_linux_pid = None  # The HTTP stub owns no processes.
            ui.quit()
            server.shutdown()
            thread.join(timeout=2)


def test_ssh_prompt_does_not_inherit_the_attachment_timeout(monkeypatch):
    ui = Desktop("linux", "http://127.0.0.1:4723", Mock(), Mock())
    ui.session = Mock()
    ui.client_pid = Mock(side_effect=[123, 456])
    ui.application_pids = Mock(return_value={123, 456})
    ui.expect = Mock()
    prompt = Mock()
    monkeypatch.setattr("jam_e2e.driver.webdriver.Remote", Mock(return_value=prompt))
    ui.dialog("SSH Authentication")
    prompt.execute.assert_called_once_with("atspiImplicitWait", {"ms": 5})
    ui.expect.assert_called_once_with("SSH Authentication")
