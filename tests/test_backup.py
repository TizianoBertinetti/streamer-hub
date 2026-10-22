"""Tests de backup.py: exportar e importar los ajustes del streamer."""
import json
import os
import sys
import zipfile

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from backup import export_backup, import_backup, read_backup  # noqa: E402


def make_app(root, settings, config, custom=None):
    os.makedirs(root / "backend" / "public_alerts" / "custom", exist_ok=True)
    (root / "hub_settings.json").write_text(json.dumps(settings), encoding="utf-8")
    (root / "backend" / "config.json").write_text(json.dumps(config), encoding="utf-8")
    for name, data in (custom or {}).items():
        (root / "backend" / "public_alerts" / "custom" / name).write_bytes(data)


def test_roundtrip_with_memory_settings_and_custom_files(tmp_path):
    src, dst = tmp_path / "pc1", tmp_path / "pc2"
    make_app(src, {"tts": {"enabled": False}}, {"kickUsername": "uplifto"}, {"sonido_sub_x.mp3": b"ID3abc"})
    zpath = str(tmp_path / "copia.zip")
    written = export_backup(zpath, str(src), settings={"tts": {"enabled": True}})   # en memoria gana
    assert "backend/public_alerts/custom/sonido_sub_x.mp3" in written
    assert "emotes_cache.json" not in written        # no existía: no se inventa

    make_app(dst, {"tts": {"enabled": False}, "viejo": 1}, {"kickUsername": "otro"})
    restored, previous = import_backup(zpath, str(dst))
    assert json.loads((dst / "hub_settings.json").read_text(encoding="utf-8")) == {"tts": {"enabled": True}}
    assert json.loads((dst / "backend" / "config.json").read_text(encoding="utf-8"))["kickUsername"] == "uplifto"
    assert (dst / "backend" / "public_alerts" / "custom" / "sonido_sub_x.mp3").read_bytes() == b"ID3abc"
    # lo que había antes quedó guardado
    old = json.loads(open(os.path.join(previous, "hub_settings.json"), encoding="utf-8").read())
    assert old["viejo"] == 1
    assert set(restored) == set(written)


def test_rejects_foreign_or_dangerous_zips(tmp_path):
    other = tmp_path / "otro.zip"
    with zipfile.ZipFile(other, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "otra-cosa"}))
    with pytest.raises(ValueError):
        read_backup(str(other))

    evil = tmp_path / "malo.zip"
    with zipfile.ZipFile(evil, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
        zf.writestr("../../Windows/evil.txt", "x")
    with pytest.raises(ValueError):
        read_backup(str(evil))

    nested = tmp_path / "anidado.zip"
    with zipfile.ZipFile(nested, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
        zf.writestr("backend/public_alerts/custom/sub/../../../../server.js", "x")
    with pytest.raises(ValueError):
        read_backup(str(nested))

    broken = tmp_path / "roto.zip"
    with zipfile.ZipFile(broken, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
        zf.writestr("hub_settings.json", "{no es json")
    with pytest.raises(ValueError):
        read_backup(str(broken))

    with pytest.raises(ValueError):
        read_backup(str(tmp_path / "no_existe.zip"))


def test_obs_password_never_goes_in_the_zip_and_survives_import(tmp_path):
    src, dst = tmp_path / "pc1", tmp_path / "pc2"
    make_app(src, {"obs_password": "secreta", "tts": {"enabled": True}}, {})
    zpath = str(tmp_path / "copia.zip")
    export_backup(zpath, str(src))                                    # desde el disco
    export_backup(str(tmp_path / "mem.zip"), str(src), settings={"obs_password": "secreta", "x": 1})
    for path in (zpath, str(tmp_path / "mem.zip")):
        with zipfile.ZipFile(path) as zf:
            assert b"secreta" not in zf.read("hub_settings.json")

    make_app(dst, {"obs_password": "la-de-esta-pc"}, {})
    import_backup(zpath, str(dst))
    data = json.loads((dst / "hub_settings.json").read_text(encoding="utf-8"))
    assert data == {"obs_password": "la-de-esta-pc", "tts": {"enabled": True}}


def test_ai_keys_never_go_in_the_zip_and_survive_import(tmp_path):
    src, dst = tmp_path / "pc1", tmp_path / "pc2"
    make_app(src, {"aichar": {"gemini_key": "AIza-secreta", "openai_key": "sk-secreta", "main": "pato"}}, {})
    zpath = str(tmp_path / "copia.zip")
    export_backup(zpath, str(src))
    with zipfile.ZipFile(zpath) as zf:
        raw = zf.read("hub_settings.json")
    assert b"secreta" not in raw
    assert json.loads(raw) == {"aichar": {"main": "pato"}}

    make_app(dst, {"aichar": {"gemini_key": "la-de-esta-pc"}}, {})
    import_backup(zpath, str(dst))
    data = json.loads((dst / "hub_settings.json").read_text(encoding="utf-8"))
    assert data == {"aichar": {"main": "pato", "gemini_key": "la-de-esta-pc"}}


def test_roundtrip_keeps_ai_character_files_with_subfolders(tmp_path):
    src, dst = tmp_path / "pc1", tmp_path / "pc2"
    make_app(src, {}, {})
    model = src / "backend" / "public_aichar" / "chars" / "pato" / "modelo"
    os.makedirs(model)
    (model / "pato.model3.json").write_text("{}", encoding="utf-8")
    (src / "backend" / "public_aichar" / "chars" / "pato" / "idle.png").write_bytes(b"PNG")
    zpath = str(tmp_path / "copia.zip")
    written = export_backup(zpath, str(src))
    assert "backend/public_aichar/chars/pato/modelo/pato.model3.json" in written
    assert "backend/public_aichar/chars/pato/idle.png" in written

    make_app(dst, {}, {})
    import_backup(zpath, str(dst))
    assert (dst / "backend" / "public_aichar" / "chars" / "pato" / "idle.png").read_bytes() == b"PNG"

    loose = tmp_path / "suelto.zip"
    with zipfile.ZipFile(loose, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
        zf.writestr("backend/public_aichar/chars/suelto.js", "x")   # fuera de la carpeta de un personaje
    with pytest.raises(ValueError):
        read_backup(str(loose))

def test_rejects_pages_and_scripts_in_served_folders(tmp_path):
    # Esas carpetas las sirve el servidor en orígenes que el bus acepta (C-16)
    for name in ("backend/public_alerts/custom/alerta.html", "backend/public_alerts/custom/x.js",
                 "backend/public_alerts/custom/logo.svg", "backend/public_aichar/chars/pato/inyectado.js",
                 "backend/public_aichar/chars/pato/modelo/index.html",
                 "backend/public_alerts/custom/modelo.json"):
        bad = tmp_path / "malo.zip"
        with zipfile.ZipFile(bad, "w") as zf:
            zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
            zf.writestr(name, "x")
        with pytest.raises(ValueError):
            read_backup(str(bad))
        bad.unlink()
    ok = tmp_path / "bueno.zip"
    with zipfile.ZipFile(ok, "w") as zf:
        zf.writestr("manifest.json", json.dumps({"app": "streamer-hub", "format": 1}))
        for name in ("backend/public_alerts/custom/sub.MP3", "backend/public_aichar/chars/pato/m/m.moc3",
                     "backend/public_aichar/chars/pato/m/cara.exp3.json"):
            zf.writestr(name, "{}" if name.endswith(".json") else "x")
    assert len(read_backup(str(ok))["files"]) == 3
