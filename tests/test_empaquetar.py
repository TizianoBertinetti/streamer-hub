"""Tests de tools/empaquetar.py: el .zip solo lleva lo de la lista blanca."""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "tools"))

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
    }
    for rel, text in files.items():
        path = tmp_path / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    assert sorted(empaquetar.files_to_pack(str(tmp_path))) == [
        "app/deck.py", "assets/kick.ico", "assets/mods/rdr2/ChaosMod/config.json",
        "backend/public_alerts/index.html", "backend/server.js", "streamer_hub.pyw",
    ]
