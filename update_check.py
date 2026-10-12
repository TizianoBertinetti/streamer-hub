"""Aviso de versión nueva.

La versión de esta copia está en el archivo `VERSION` (la escribe `tools/empaquetar.py`). Al abrir,
la app baja un JSON chico de `UPDATE_URL` con la última versión publicada:

    {"version": "2026.10.12", "url": "https://…/Streamer Hub.zip", "notes": "Qué cambió"}

Con `UPDATE_URL` vacío no se consulta nada. Tiene que ser una dirección pública (el repo es privado):
por ejemplo un gist o un archivo en un sitio propio.
"""
from __future__ import annotations

import json
import os
import urllib.request

from PySide6.QtCore import QThread, Signal

UPDATE_URL = ""
VERSION_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "VERSION")


def current_version() -> str:
    try:
        with open(VERSION_PATH, encoding="utf-8") as f:
            return f.read().strip()
    except OSError:
        return ""


def version_key(text: str) -> tuple:
    """"2026.10.12" -> (2026, 10, 12): se comparan los números, no el texto."""
    parts = []
    for chunk in str(text).replace("-", ".").split("."):
        digits = "".join(c for c in chunk if c.isdigit())
        parts.append(int(digits) if digits else 0)
    return tuple(parts)


def is_newer(remote: str, local: str) -> bool:
    return bool(remote) and version_key(remote) > version_key(local or "0")


class UpdateCheck(QThread):
    """Consulta la última versión en otro hilo. `found` solo si hay una más nueva que esta."""

    found = Signal(dict)

    def __init__(self, url: str = "", parent=None):
        super().__init__(parent)
        self.url = url or UPDATE_URL

    def run(self):
        if not self.url.startswith("https://"):
            return
        try:
            req = urllib.request.Request(self.url, headers={"User-Agent": "StreamerHub"})
            with urllib.request.urlopen(req, timeout=10) as r:
                data = json.loads(r.read(65536).decode("utf-8"))
        except (OSError, ValueError):
            return
        if isinstance(data, dict) and is_newer(str(data.get("version", "")), current_version()):
            self.found.emit({"version": str(data.get("version", "")), "url": str(data.get("url", "")),
                             "notes": str(data.get("notes", ""))[:300]})
