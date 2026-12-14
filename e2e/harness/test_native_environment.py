"""An input-source change must remain recoverable when its reply is lost."""

import json
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

import pytest

from jam_e2e.driver import Desktop


def test_failed_layout_change_still_restores_the_previous_native_layout():
    ui = Desktop("linux", "unused", Mock(), Mock())
    ui.activate = Mock()
    current = "us"

    def call(command, request):
        nonlocal current
        assert command == "linux: keyboardLayout"
        before = current
        if not request.get("inspect"):
            current = request["layout"]
            if current == "fr":
                raise ConnectionError("Native layout changed before the reply was lost")
        return {"before": before, "selected": request["layout"]}

    ui.session = Mock()
    ui.session.execute_script.side_effect = call
    with pytest.raises(ConnectionError, match="reply was lost"):
        ui.input_source("French")
    assert current == "fr"
    ui.restore_input_source()
    assert current == "us"
    assert ui.input_sources == []


@pytest.mark.parametrize("failed", [False, True])
def test_raw_unicode_preserves_native_source_and_does_not_retry(tmp_path, failed, monkeypatch):
    monkeypatch.setattr("jam_e2e.driver.observer", lambda path: str(path.with_suffix("")))
    ui = Desktop("macos", "unused", Path("/owned/Jam.app"), SimpleNamespace(repo=tmp_path))
    ui.activate_owned_client = Mock()
    ui.client_pid = Mock(return_value=123)
    ui.input_source = Mock(side_effect=AssertionError("Unicode must not change native preferences"))
    previous = {"before": "com.apple.keylayout.US", "restore_disable": []}
    ui.input_sources.append(previous)
    commands = []

    def native(command):
        commands.append(command)
        assert Path(command[0]).name == "unicode-keys"
        assert command[1:] == ["/owned/Jam.app", "123", "日本語"]
        if failed:
            raise ConnectionError("Native event delivery failed")
        return SimpleNamespace(stdout=json.dumps({"source": "com.apple.keylayout.French", "key_events": 6}))

    ui.native_input_command = native
    if failed:
        with pytest.raises(ConnectionError, match="Native event delivery failed"):
            ui.type("日本語")
    else:
        ui.type("日本語")
        assert ui.observations[-1]["source"] == "com.apple.keylayout.French"
    assert ui.input_sources == [previous]
    ui.input_source.assert_not_called()
    assert len(commands) == 1


def test_each_observer_is_compiled_once(tmp_path, monkeypatch):
    from jam_e2e.swift import observer

    calls = []
    monkeypatch.setattr("jam_e2e.swift.subprocess.run", lambda argv, **_: calls.append(argv))
    source = tmp_path / "observer.swift"
    first = observer(source)
    assert observer(source) == first
    assert observer(tmp_path / "other.swift") != first
    assert len(calls) == 2
    assert calls[0] == ["/usr/bin/swiftc", str(source), "-o", first]


def test_packaged_observers_require_the_matching_source(tmp_path, monkeypatch):
    from jam_e2e import swift

    source = tmp_path / "input.swift"
    source.write_text("first version")
    dest = tmp_path / "observers"

    def compile_helper(command, **_):
        binary = Path(command[-1])
        binary.write_bytes(b"compiled")
        binary.chmod(0o755)

    compiler = Mock(side_effect=compile_helper)
    monkeypatch.setattr(swift.subprocess, "run", compiler)
    swift.build_observers(tmp_path, dest)
    monkeypatch.setenv("JAM_E2E_OBSERVERS", str(dest))
    assert Path(swift.observer(source)).read_bytes() == b"compiled"
    source.write_text("second version")
    with pytest.raises(FileNotFoundError, match="input"):
        swift.observer(source)
    compiler.assert_called_once()
