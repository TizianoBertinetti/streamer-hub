"""El overlay de Personajes IA no carga código de internet (N-06 de la auditoría v2)."""
import hashlib
import os
import re
import sys

import pytest

import aichar

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PUBLIC = os.path.join(ROOT, "backend", "public_aichar")
sys.path.insert(0, os.path.join(ROOT, "tools"))

import empaquetar  # noqa: E402


def test_overlay_loads_nothing_from_the_internet():
    for name in ("aichar.js", "index.html"):
        with open(os.path.join(PUBLIC, name), encoding="utf-8") as f:
            source = f.read()
        assert not re.search(r"""(src=|['"])https?://""", source), name


def test_vendored_files_match_the_hashes_in_leeme():
    with open(os.path.join(PUBLIC, "vendor", "LEEME.md"), encoding="utf-8") as f:
        table = f.read()
    rows = re.findall(r"\| `([\w.-]+\.js)` \|.*\| `([0-9a-f]{64})` \|", table)
    assert {name for name, _ in rows} == {"pixi.min.js", "pixi-live2d-display-cubism4.min.js"}
    for name, digest in rows:
        with open(os.path.join(PUBLIC, "vendor", name), "rb") as f:
            assert hashlib.sha256(f.read()).hexdigest() == digest, name


def test_cubism_core_download_checks_what_it_got(tmp_path):
    good = b"var Live2DCubismCore; /* motor */"
    path = aichar.download_cubism_core(str(tmp_path), fetch=lambda url: good)
    assert aichar.has_cubism_core(str(tmp_path)) and open(path, "rb").read() == good
    with pytest.raises(ValueError, match="no parece"):
        aichar.download_cubism_core(str(tmp_path / "otra"), fetch=lambda url: b"<html>error</html>")
    assert not aichar.has_cubism_core(str(tmp_path / "otra"))

    def offline(url):
        raise OSError("sin internet")
    with pytest.raises(ValueError, match="No se pudo bajar"):
        aichar.download_cubism_core(str(tmp_path / "x"), fetch=offline)


def test_cubism_core_never_goes_in_the_package(tmp_path):
    for rel in ("backend/public_aichar/vendor/live2dcubismcore.min.js", "backend/public_aichar/vendor/pixi.min.js"):
        path = tmp_path / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("x", encoding="utf-8")
    packed = empaquetar.files_to_pack(str(tmp_path))
    assert "backend/public_aichar/vendor/pixi.min.js" in packed
    assert "backend/public_aichar/vendor/live2dcubismcore.min.js" not in packed
