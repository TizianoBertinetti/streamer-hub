"""Tests de tools/armar_instalador.py y de installer/streamer_hub.iss."""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tools"))

import armar_instalador as ai  # noqa: E402


def test_stage_app_writes_version_and_blank_config_but_no_user_config(tmp_path):
    stage = tmp_path / "Streamer Hub"
    ai.stage_app(str(stage), "2026.10.20")
    assert (stage / "VERSION").read_text(encoding="utf-8") == "2026.10.20\n"
    assert (stage / "backend" / "config.default.json").exists()
    assert (stage / "requirements-lock.txt").exists()            # el .iss arma el .venv con esto
    assert not (stage / "backend" / "config.json").exists()     # el .iss la copia solo si no existe
    assert (stage / "streamer_hub.pyw").exists() and (stage / "app" / "hub_paths.py").exists()
    assert not (stage / "hub_settings.json").exists()


def test_iss_keeps_user_config_on_update():
    with open(os.path.join(ROOT, "installer", "streamer_hub.iss"), encoding="utf-8-sig") as f:
        iss = f.read()
    assert 'Excludes: "backend\\config.default.json"' in iss
    assert 'DestName: "config.json"; Flags: onlyifdoesntexist' in iss
    assert "PrivilegesRequired=lowest" in iss


def test_iss_does_not_bundle_python_or_node_and_uses_the_venv():
    with open(os.path.join(ROOT, "installer", "streamer_hub.iss"), encoding="utf-8-sig") as f:
        iss = f.read()
    assert "runtime" not in iss
    assert '{app}\\.venv\\Scripts\\pythonw.exe' in iss
    assert "requirements-lock.txt" in iss
    assert "--require-hashes" in iss
    assert "InfoBeforeFile=antes_de_instalar.txt" in iss
    assert os.path.exists(os.path.join(ROOT, "installer", "antes_de_instalar.txt"))
