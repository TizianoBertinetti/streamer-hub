"""Un solo escritor de config.json (A-3 de la auditoría v2): con el servidor andando escribe Node."""
import json

import hub_server


class Recorder:
    def __init__(self, monkeypatch, state):
        self.calls = []
        self.mgr = hub_server.ServerManager()
        self.mgr.state = state
        monkeypatch.setattr(hub_server, "write_config", lambda data: self.calls.append(("write", data)))
        monkeypatch.setattr(self.mgr, "push_config", lambda data: self.calls.append(("push", data)))
        monkeypatch.setattr(self.mgr, "push_filters", lambda data: self.calls.append(("filters", data)))
        monkeypatch.setattr(self.mgr, "restart", lambda: self.calls.append(("restart",)))
        monkeypatch.setattr(self.mgr, "start", lambda: self.calls.append(("start",)))


def test_running_server_gets_the_change_and_the_app_does_not_write(monkeypatch):
    r = Recorder(monkeypatch, "running")
    r.mgr.save_config({"kickUsername": "uplifto"})
    r.mgr.save_filters({"x": 1}, {"chatFilters": {}})
    assert r.calls == [("push", {"kickUsername": "uplifto"}), ("filters", {"chatFilters": {}})]


def test_stopped_server_the_app_writes(monkeypatch):
    r = Recorder(monkeypatch, "stopped")
    r.mgr.save_config({"kickUsername": "uplifto"})
    assert r.calls == [("write", {"kickUsername": "uplifto"}), ("restart",)]


def test_ports_are_written_with_node_stopped(monkeypatch):
    r = Recorder(monkeypatch, "running")
    monkeypatch.setattr(r.mgr, "is_running", lambda: True)
    r.mgr.restart_with_config({"ports": {"multichat": 4000}})
    assert r.calls == [("restart",)]                        # todavía no escribió: Node sigue andando
    monkeypatch.setattr(r.mgr, "_remove_pid_file", lambda: None)
    r.mgr._on_finished(0, 0)                                # Node terminó: recién ahí se escribe
    assert ("write", {"ports": {"multichat": 4000}}) in r.calls


def test_write_config_is_atomic(tmp_path, monkeypatch):
    path = tmp_path / "config.json"
    monkeypatch.setattr(hub_server, "CONFIG_PATH", str(path))
    hub_server.write_config({"a": 1})
    assert json.loads(path.read_text(encoding="utf-8")) == {"a": 1}
    assert not (tmp_path / "config.json.tmp").exists()
