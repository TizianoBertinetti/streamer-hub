"""Tests de hub_settings.py (ajustes de la app) y de los puertos de cada herramienta (hub_server.py)."""
import json
import os
import socket

import pytest
from PySide6.QtCore import QCoreApplication

import hub_server
import hub_settings
from hub_settings import DEFAULTS

app = QCoreApplication.instance() or QCoreApplication([])

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(ROOT, "backend")


# --- hub_settings ---

@pytest.fixture
def settings_path(tmp_path, monkeypatch):
    path = tmp_path / "hub_settings.json"
    monkeypatch.setattr(hub_settings, "SETTINGS_PATH", str(path))
    return path


def test_load_without_file_returns_defaults(settings_path):
    data = hub_settings.load_settings()
    assert data == DEFAULTS
    data["tts"]["platforms"]["kick"] = False          # es una copia: DEFAULTS no cambia
    assert DEFAULTS["tts"]["platforms"]["kick"] is True


def test_load_corrupt_file_falls_back_to_defaults(settings_path):
    settings_path.write_text("{ esto no es json", encoding="utf-8")
    assert hub_settings.load_settings() == DEFAULTS


def test_load_merges_nested_defaults_and_keeps_user_values(settings_path):
    settings_path.write_text(json.dumps({
        "tts": {"cooldown": 5, "platforms": {"kick": False}},
        "dark_mode": True,
        "clave_vieja": 1,
    }), encoding="utf-8")
    data = hub_settings.load_settings()
    assert data["tts"]["cooldown"] == 5
    assert data["tts"]["platforms"] == {"kick": False, "tiktok": True, "twitch": True, "youtube": True}
    assert data["tts"]["max_queue"] == DEFAULTS["tts"]["max_queue"]   # faltaba: se completa
    assert data["videoshare"] == DEFAULTS["videoshare"]               # sección entera faltante
    assert data["dark_mode"] is True
    assert data["clave_vieja"] == 1                                   # lo desconocido no se borra


def test_empty_dict_defaults_are_not_filled_with_user_entries(settings_path):
    # "voices" es {} en DEFAULTS: lo que cargó el usuario queda tal cual
    settings_path.write_text(json.dumps({"tts": {"voices": {"Sabina": {"enabled": False}}}}), encoding="utf-8")
    assert hub_settings.load_settings()["tts"]["voices"] == {"Sabina": {"enabled": False}}


def test_save_roundtrip_is_atomic(settings_path):
    data = hub_settings.load_settings()
    data["tts"]["default_command"] = "!decí"
    hub_settings.save_settings(data)
    assert not os.path.exists(str(settings_path) + ".tmp")
    assert json.loads(settings_path.read_text(encoding="utf-8"))["tts"]["default_command"] == "!decí"
    assert hub_settings.load_settings()["tts"]["default_command"] == "!decí"


# --- tools.json ---

def test_tools_have_unique_ports_and_their_web_files():
    ports = [tool["defaultPort"] for tool in hub_server.TOOLS.values()]
    assert len(ports) == len(set(ports))
    assert hub_server.TOOLS["multichat"]["defaultPort"] == 3000
    for tool_id, tool in hub_server.TOOLS.items():
        assert tool["name"], tool_id
        assert tool["obsPath"].startswith("/"), tool_id
        assert os.path.isfile(os.path.join(BACKEND, tool["publicDir"], "index.html")), tool_id


# --- puertos (hub_server) ---

@pytest.fixture
def config_path(tmp_path, monkeypatch):
    path = tmp_path / "config.json"
    monkeypatch.setattr(hub_server, "CONFIG_PATH", str(path))
    return path


def test_read_ports_uses_defaults_and_user_choice(config_path):
    config_path.write_text(json.dumps({"ports": {"alerts": "4002"}}), encoding="utf-8")
    ports = hub_server.read_ports()
    assert ports["alerts"] == 4002
    assert ports["multichat"] == 3000
    assert set(ports) == set(hub_server.TOOLS)


def test_read_ports_migrates_legacy_single_port(config_path):
    config_path.write_text(json.dumps({"kickUsername": "canal", "port": 3100}), encoding="utf-8")
    assert hub_server.read_ports()["multichat"] == 3100
    saved = json.loads(config_path.read_text(encoding="utf-8"))
    assert "port" not in saved
    assert saved["ports"] == {"multichat": 3100}
    assert saved["kickUsername"] == "canal"


def test_read_config_without_file_is_empty(config_path):
    assert hub_server.read_config() == {}


def test_urls_use_ipv4_loopback_and_current_port(monkeypatch):
    monkeypatch.setitem(hub_server.PORTS, "community", 4555)
    assert hub_server.tool_url("community", "/goals.html") == "http://127.0.0.1:4555/goals.html"
    assert hub_server.obs_url("community") == "http://127.0.0.1:4555/"


def test_port_is_free_detects_a_busy_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        s.listen()
        busy = s.getsockname()[1]
        assert hub_server.port_is_free(busy) is False
    assert hub_server.port_is_free(busy) is True


def test_requirements_check_modules_message(tmp_path):
    import requirements_check

    items = requirements_check.check(base_dir=str(tmp_path), which=lambda cmd: None, has_module=lambda name: False)
    modules_item = next(i for i in items if i["key"] == "modules")
    assert modules_item["state"] == "error"
    assert "backend/0_Instalar.bat" in modules_item["fix"]
    assert "Node.js" in modules_item["fix"]
    assert "1_Instalar.bat" not in modules_item["fix"]


def test_requirements_check_notices_a_new_node_dependency(tmp_path):
    import json

    import requirements_check

    backend = tmp_path / "backend"
    (backend / "node_modules" / "express").mkdir(parents=True)
    (backend / "node_modules" / "express" / "package.json").write_text("{}")
    (backend / "package.json").write_text(json.dumps({"dependencies": {"express": "^4", "ws": "8.21.3"}}))
    assert requirements_check.missing_node_modules(str(tmp_path)) == ["ws"]
    item = next(i for i in requirements_check.check(str(tmp_path), which=lambda c: None, has_module=lambda n: False)
                if i["key"] == "modules")
    assert item["state"] == "error" and "ws" in item["text"]
    (backend / "node_modules" / "ws").mkdir()
    (backend / "node_modules" / "ws" / "package.json").write_text("{}")
    assert requirements_check.missing_node_modules(str(tmp_path)) == []