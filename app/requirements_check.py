"""Lo que la app necesita instalado en la compu, para mostrarlo en Inicio.

`check()` no corre ningún programa: solo mira si están (PATH y carpetas), así que es instantáneo.
"""
from __future__ import annotations

import importlib.util
import os
import shutil
from hub_paths import ROOT

BASE_DIR = ROOT


def check(base_dir: str = BASE_DIR, which=shutil.which, has_module=None) -> list[dict]:
    """[{key, name, state ("ok" | "warn" | "error"), text, fix}] — `fix` es qué hacer si falta."""
    has_module = has_module or (lambda name: importlib.util.find_spec(name) is not None)
    node = bool(which("node"))
    modules = os.path.isdir(os.path.join(base_dir, "backend", "node_modules"))
    ffmpeg = bool(which("ffmpeg")) and bool(which("ffprobe"))
    items = [
        {"key": "node", "name": "Node.js", "state": "ok" if node else "error",
         "text": "Instalado" if node else "Falta",
         "fix": "" if node else "Sin Node.js no arranca el servidor local (chat, alertas y fuentes de OBS). "
                                "Instalalo con «winget install OpenJS.NodeJS.LTS» o desde nodejs.org y reabrí la app."},
        {"key": "modules", "name": "Servidor local", "state": "ok" if modules else "error",
         "text": "Instalado" if modules else "Sin instalar",
         "fix": "" if modules else "Faltan las dependencias de Node.js para el servidor local: corré «backend/0_Instalar.bat» "
                                   "(o «npm install» en la carpeta backend) o volvé a correr el instalador si usás la app instalada."},
        {"key": "ffmpeg", "name": "ffmpeg", "state": "ok" if ffmpeg else "warn",
         "text": "Instalado" if ffmpeg else "Falta (solo Clipper)",
         "fix": "" if ffmpeg else "Sin ffmpeg el Clipper no puede cortar ni exportar; el resto anda igual. "
                                  "Instalalo con «winget install Gyan.FFmpeg» y reabrí la app."},
    ]
    whisper = has_module("faster_whisper")
    items.append({"key": "whisper", "name": "Subtítulos automáticos", "state": "ok" if whisper else "idle",
                  "text": "Instalado" if whisper else "Opcional",
                  "fix": "" if whisper else "Los subtítulos del Clipper se instalan desde Clipper → Editor."})
    return items


def problems(items) -> list[dict]:
    return [i for i in items if i["state"] in ("error", "warn")]
