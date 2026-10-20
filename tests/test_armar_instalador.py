"""Tests de tools/armar_instalador.py y del Node/ffmpeg propios de la copia instalada (hub_paths)."""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tools"))

import armar_instalador as ai  # noqa: E402
import hub_paths  # noqa: E402


def test_stage_app_writes_version_and_blank_config_but_no_user_config(tmp_path):
    stage = tmp_path / "Streamer Hub"
    ai.stage_app(str(stage), "2026.10.20")
    assert (stage / "VERSION").read_text(encoding="utf-8") == "2026.10.20\n"
    assert (stage / "backend" / "config.default.json").exists()
    assert not (stage / "backend" / "config.json").exists()     # el .iss la copia solo si no existe
    assert (stage / "streamer_hub.pyw").exists() and (stage / "app" / "hub_paths.py").exists()
    assert not (stage / "hub_settings.json").exists()


def test_iss_keeps_user_config_on_update():
    with open(os.path.join(ROOT, "installer", "streamer_hub.iss"), encoding="utf-8") as f:
        iss = f.read()
    assert 'Excludes: "backend\\config.default.json"' in iss
    assert 'DestName: "config.json"; Flags: onlyifdoesntexist' in iss
    assert "PrivilegesRequired=lowest" in iss


def test_nupkg_keeps_only_tools_folder():
    names = ["python.nuspec", "tools/", "tools/python.exe", "tools/Lib/os.py", "build/native/python.props"]
    assert ai.nupkg_members(names) == [("tools/python.exe", "python.exe"), ("tools/Lib/os.py", "Lib/os.py")]


def test_sha256_for_finds_exact_file():
    sums = "aaa  node-v1-win-x64.7z\nbbb  node-v1-win-x64.zip\n"
    assert ai.sha256_for(sums, "node-v1-win-x64.zip") == "bbb"


def test_bundled_runtime_goes_first_in_path(tmp_path):
    (tmp_path / "runtime" / "node").mkdir(parents=True)
    env = {"PATH": "otro"}
    added = hub_paths.add_bundled_runtime(str(tmp_path), env)
    assert added == [str(tmp_path / "runtime" / "node")]           # ffmpeg no está: no se suma
    assert env["PATH"].split(os.pathsep) == [added[0], "otro"]


def test_without_runtime_path_is_untouched(tmp_path):
    env = {"PATH": "otro"}
    assert hub_paths.add_bundled_runtime(str(tmp_path), env) == []
    assert env == {"PATH": "otro"}
