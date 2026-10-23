"""Tests de tools/empaquetar.py: el .zip solo lleva lo de la lista blanca."""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tools"))

import empaquetar  # noqa: E402


def test_only_whitelisted_files_and_never_user_state(tmp_path):
    files = {
        "streamer_hub.pyw": "", "app/deck.py": "", "app/__pycache__/deck.pyc": "",
        "assets/kick.ico": "", "assets/mods/rdr2/ChaosMod/config.json": "{}",
        "backend/server.js": "", "backend/public_alerts/index.html": "",
        "backend/public_alerts/custom/mio.mp3": "", "backend/node_modules/x/index.js": "",
        # estado del usuario y basura: nunca
        "hub_settings.json": "", "subathon.json": "", "points.json": "", "backend/config.json": "",
        "backend/chat_history.json": "", "app/kick.json": "", "java_pid1.hprof": "", "pc.rar": "",
        "notas_privadas.txt": "", "backend/algo_nuevo.json": "", ".env": "", "app/.env": "",
        "tests/test_x.py": "", "_archive/viejo.py": "",
        "backend/origin.js": "", "backend/origin.test.js": "", "backend/tests/x.test.js": "",
    }
    for rel, text in files.items():
        path = tmp_path / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    assert sorted(empaquetar.files_to_pack(str(tmp_path))) == [
        "app/deck.py", "assets/kick.ico", "assets/mods/rdr2/ChaosMod/config.json",
        "backend/origin.js", "backend/public_alerts/index.html", "backend/server.js", "streamer_hub.pyw",
    ]


def test_every_local_require_of_the_server_is_packed():
    # Si server.js (o un módulo suyo) requiere './algo' y no va en el paquete, el servidor no arranca
    packed = set(empaquetar.files_to_pack(ROOT))
    pending, seen = ["backend/server.js"], set()
    while pending:
        rel = pending.pop()
        if rel in seen:
            continue
        seen.add(rel)
        assert rel in packed, f"{rel} lo usa el servidor pero no va en el paquete"
        with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
            source = f.read()
        for dep in re.findall(r"""require\(\s*['"](\.{1,2}/[^'"]+)['"]\s*\)""", source):
            path = os.path.normpath(os.path.join(os.path.dirname(rel), dep)).replace(os.sep, "/")
            if not path.endswith((".js", ".json")):
                path += ".js"
            pending.append(path)
    assert {"backend/origin.js", "backend/config_schema.js"} <= seen


def test_instalar_script_uses_python_314_winget_id():
    assert "Python.Python.3.14" in empaquetar.INSTALAR
    assert "Python.Python.3.12" not in empaquetar.INSTALAR
