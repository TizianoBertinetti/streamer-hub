"""Tests de secret_store.py: claves cifradas con DPAPI (simulado fuera de Windows)."""
import json
import sys

import hub_settings
import pytest
import secret_store


@pytest.fixture
def fake_dpapi(monkeypatch):
    """Un "cifrado" reversible que deja ver si algo quedó en claro."""
    monkeypatch.setattr(secret_store, "available", lambda: True)
    monkeypatch.setattr(secret_store, "protect", lambda b: b"X" + bytes(reversed(b)))

    def unprotect(b):
        if not b.startswith(b"X"):
            raise OSError("otro usuario")
        return bytes(reversed(b[1:]))
    monkeypatch.setattr(secret_store, "unprotect", unprotect)


def test_without_dpapi_files_stay_plain_json(tmp_path, monkeypatch):
    monkeypatch.setattr(secret_store, "available", lambda: False)
    path = str(tmp_path / "sub" / "kick.json")
    secret_store.save_json(path, {"refresh_token": "abc"})
    assert json.loads(open(path, encoding="utf-8").read()) == {"refresh_token": "abc"}
    assert secret_store.encrypt_value("abc") == "abc"


def test_files_are_encrypted_and_old_plain_files_still_load(tmp_path, fake_dpapi):
    path = str(tmp_path / "kick.json")
    with open(path, "w", encoding="utf-8") as f:              # archivo de una versión anterior
        json.dump({"client_secret": "viejo"}, f)
    assert secret_store.load_json(path) == {"client_secret": "viejo"}

    secret_store.save_json(path, {"client_secret": "nuevo"})
    raw = open(path, "rb").read()
    assert raw.startswith(secret_store.FILE_MAGIC) and b"nuevo" not in raw
    assert secret_store.load_json(path) == {"client_secret": "nuevo"}


def test_values_roundtrip_and_unreadable_ones_become_empty(fake_dpapi):
    enc = secret_store.encrypt_value("clave-obs")
    assert enc.startswith(secret_store.PREFIX) and "clave-obs" not in enc
    assert secret_store.decrypt_value(enc) == "clave-obs"
    assert secret_store.encrypt_value(enc) == enc               # no se cifra dos veces
    assert secret_store.encrypt_value("") == ""
    assert secret_store.decrypt_value("en-claro") == "en-claro"  # migración
    assert secret_store.decrypt_value(secret_store.PREFIX + "Zm9v") == ""   # de otra PC


def test_settings_keep_obs_password_encrypted_on_disk(tmp_path, monkeypatch, fake_dpapi):
    path = str(tmp_path / "hub_settings.json")
    monkeypatch.setattr(hub_settings, "SETTINGS_PATH", path)
    settings = hub_settings.load_settings()
    settings["obs_password"] = "clave-obs"
    hub_settings.save_settings(settings)
    assert settings["obs_password"] == "clave-obs"              # en memoria no cambia
    on_disk = json.loads(open(path, encoding="utf-8").read())
    assert on_disk["obs_password"].startswith(secret_store.PREFIX)
    assert hub_settings.load_settings()["obs_password"] == "clave-obs"


def test_settings_keep_ai_keys_encrypted_on_disk(tmp_path, monkeypatch, fake_dpapi):
    path = str(tmp_path / "hub_settings.json")
    monkeypatch.setattr(hub_settings, "SETTINGS_PATH", path)
    settings = hub_settings.load_settings()
    settings["aichar"]["gemini_key"] = "AIza-clave"
    settings["aichar"]["openai_key"] = ""
    hub_settings.save_settings(settings)
    assert settings["aichar"]["gemini_key"] == "AIza-clave"     # en memoria no cambia
    on_disk = json.loads(open(path, encoding="utf-8").read())
    assert on_disk["aichar"]["gemini_key"].startswith(secret_store.PREFIX)
    assert on_disk["aichar"]["openai_key"] == ""                 # vacío queda vacío
    assert "AIza-clave" not in open(path, encoding="utf-8").read()
    loaded = hub_settings.load_settings()
    assert loaded["aichar"]["gemini_key"] == "AIza-clave"
    assert loaded["aichar"]["gemini_model"] == "gemini-2.5-flash"   # el resto de la sección, intacto


@pytest.mark.skipif(sys.platform != "win32", reason="DPAPI real solo en Windows")
def test_real_dpapi_roundtrip():
    assert secret_store.unprotect(secret_store.protect(b"hola")) == b"hola"
