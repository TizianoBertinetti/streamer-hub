"""Instalación y revisión del Chaos Mod de RDR2 (fork para Streamer Hub, en mods/ChaosModRDR).

La app trae el mod compilado en assets/mods/rdr2 (ChaosMod.asi + ChaosMod/config.json) y lo copia
a la carpeta del juego. Script Hook RDR2 (ScriptHookRDR2.dll + dinput8.dll) lo instala el streamer
desde la página de Alexander Blade: no se puede redistribuir.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
from dataclasses import dataclass, field

from hub_paths import ROOT

BUNDLE_DIR = os.path.join(ROOT, "assets", "mods", "rdr2")
ASI_NAME = "ChaosMod.asi"
CONFIG_REL = os.path.join("ChaosMod", "config.json")
SCRIPTHOOK_URL = "https://www.dev-c.com/rdr2/scripthookrdr2/"
# Nombre con el que se guarda una copia de lo que había antes de instalar (una sola vez)
BACKUP_SUFFIX = ".original"


@dataclass
class Rdr2Check:
    """Qué hay en la carpeta del juego."""
    game_found: bool = False
    scripthook: bool = False
    asi_loader: bool = False
    mod_installed: bool = False
    mod_up_to_date: bool = False
    config: dict = field(default_factory=dict)   # app, port, drawTimer, drawVotes del config.json instalado

    def problems(self, app_port: int) -> list[str]:
        if not self.game_found:
            return ["en esa carpeta no está RDR2.exe"]
        found = []
        if not self.scripthook or not self.asi_loader:
            found.append("falta Script Hook RDR2 (ScriptHookRDR2.dll y dinput8.dll)")
        if not self.mod_installed:
            found.append("el mod no está instalado")
        elif not self.mod_up_to_date:
            found.append("el mod instalado no es la versión para Streamer Hub o está desactualizado")
        if self.config:
            if self.config.get("app") is False:
                found.append("el config.json del mod tiene \"app\": false (no abre la conexión)")
            port = self.config.get("port", 9149)
            if port != app_port:
                found.append(f"el mod usa el puerto {port} y la app el {app_port}")
        return found


def _sha1(path: str) -> str | None:
    try:
        with open(path, "rb") as f:
            return hashlib.sha1(f.read()).hexdigest()
    except OSError:
        return None


def bundled_asi() -> str:
    return os.path.join(BUNDLE_DIR, ASI_NAME)


def bundled_config() -> str:
    return os.path.join(BUNDLE_DIR, CONFIG_REL)


def has_bundle() -> bool:
    return os.path.isfile(bundled_asi()) and os.path.isfile(bundled_config())


def read_config(path: str) -> dict:
    """Los valores del config.json del mod que le importan a la app."""
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    return {key: data[key] for key in ("app", "port", "drawTimer", "drawVotes") if key in data}


def write_config_values(path: str, values: dict) -> bool:
    """Cambia valores del config.json del mod sin tocar el resto (lista de efectos incluida)."""
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError):
        return False
    if not isinstance(data, dict):
        return False
    data.update(values)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False, indent=4)
        f.write("\n")
    return True


def check_game_dir(game_dir: str) -> Rdr2Check:
    check = Rdr2Check()
    if not game_dir or not os.path.isdir(game_dir):
        return check
    check.game_found = os.path.isfile(os.path.join(game_dir, "RDR2.exe"))
    check.scripthook = os.path.isfile(os.path.join(game_dir, "ScriptHookRDR2.dll"))
    check.asi_loader = os.path.isfile(os.path.join(game_dir, "dinput8.dll"))
    asi = os.path.join(game_dir, ASI_NAME)
    check.mod_installed = os.path.isfile(asi)
    check.mod_up_to_date = check.mod_installed and has_bundle() and _sha1(asi) == _sha1(bundled_asi())
    check.config = read_config(os.path.join(game_dir, CONFIG_REL))
    return check


def _backup_once(path: str):
    backup = path + BACKUP_SUFFIX
    if os.path.isfile(path) and not os.path.exists(backup):
        shutil.copy2(path, backup)


def install(game_dir: str, port: int) -> tuple[bool, str]:
    """Copia el mod a la carpeta del juego. Lo que había (el mod original) queda con ".original"."""
    if not has_bundle():
        return False, "La app no trae el mod compilado (falta assets/mods/rdr2)."
    if not os.path.isfile(os.path.join(game_dir, "RDR2.exe")):
        return False, "En esa carpeta no está RDR2.exe."
    asi = os.path.join(game_dir, ASI_NAME)
    config = os.path.join(game_dir, CONFIG_REL)
    try:
        os.makedirs(os.path.dirname(config), exist_ok=True)
        _backup_once(asi)
        _backup_once(config)
        shutil.copy2(bundled_asi(), asi)
        shutil.copy2(bundled_config(), config)
    except OSError as e:
        return False, f"No se pudo copiar: {e}. Cerrá el juego y probá de nuevo."
    if port != 9149:
        write_config_values(config, {"port": int(port)})
    return True, "Mod instalado."
