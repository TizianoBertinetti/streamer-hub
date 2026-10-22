"""Copia de seguridad de los ajustes del streamer (lo que git no guarda).

Un .zip con:
- hub_settings.json        ajustes de la app (alertas, deck, chaos, TTS, emotes...), sin la
                           contraseña de OBS ni las claves de la IA: al importar se conservan
                           las que ya estaban cargadas
- backend/config.json      usuarios de cada plataforma y puertos
- emotes_cache.json        emotes de 7TV ya descargados
- backend/public_alerts/custom/   sonidos e imágenes propios de las alertas
- backend/public_aichar/chars/    imágenes y modelos Live2D de los Personajes IA (con subcarpetas)
y un manifest.json para reconocerlo al importar.

Al importar solo se extraen esas rutas (nada fuera de la carpeta de la app) y lo que había
antes se guarda en _archive/antes_de_importar_<fecha>/.
"""

from __future__ import annotations

import json
import os
import shutil
import time
import zipfile

from hub_settings import SECRET_KEYS, get_path, set_path, without_secrets

APP_ID = "streamer-hub"
FORMAT_VERSION = 1
FILES = ("hub_settings.json", "backend/config.json", "emotes_cache.json", "points.json")
CUSTOM_DIR = "backend/public_alerts/custom"
CHARS_DIR = "backend/public_aichar/chars"
MANIFEST = "manifest.json"
# Esas carpetas las sirve el servidor en orígenes que el bus acepta: solo medios y modelos, nunca
# páginas ni scripts (.html, .js, .svg, que puede llevar scripts adentro)
MEDIA_EXT = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".mp3", ".wav", ".ogg", ".m4a", ".webm", ".mp4"}
LIVE2D_EXT = {".json", ".moc3"}   # .model3.json, .exp3.json, .physics3.json, .motion3.json... y el .moc3
# Las claves (hub_settings.SECRET_KEYS) nunca van en la copia: el .zip se comparte o se sube a la nube
_without_secrets = without_secrets


def _allowed(name: str) -> bool:
    """Solo las rutas conocidas, sin trucos (.., rutas absolutas, barras invertidas)."""
    if "\\" in name or name.startswith("/") or ":" in name:
        return False
    parts = name.split("/")
    if any(p in ("", ".", "..") for p in parts):
        return False
    if name in FILES:
        return True
    ext = os.path.splitext(name)[1].lower()
    if name.startswith(CHARS_DIR + "/"):
        # chars/<personaje>/<archivo...>
        return len(parts) > len(CHARS_DIR.split("/")) + 1 and ext in MEDIA_EXT | LIVE2D_EXT
    return (name.startswith(CUSTOM_DIR + "/") and len(parts) == len(CUSTOM_DIR.split("/")) + 1
            and ext in MEDIA_EXT)


def export_backup(dest: str, root: str, settings: dict | None = None) -> list[str]:
    """Escribe el .zip. `settings` (los ajustes en memoria) reemplaza a hub_settings.json del disco."""
    written = []
    tmp = dest + ".tmp"
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as zf:
        for name in FILES:
            path = os.path.join(root, *name.split("/"))
            if name == "hub_settings.json" and (settings is not None or os.path.isfile(path)):
                if settings is None:
                    with open(path, encoding="utf-8") as f:
                        settings = json.load(f)
                zf.writestr(name, json.dumps(_without_secrets(settings), indent=2, ensure_ascii=False))
                written.append(name)
                continue
            if os.path.isfile(path):
                zf.write(path, name)
                written.append(name)
        custom = os.path.join(root, *CUSTOM_DIR.split("/"))
        if os.path.isdir(custom):
            for fname in sorted(os.listdir(custom)):
                path = os.path.join(custom, fname)
                if os.path.isfile(path):
                    zf.write(path, f"{CUSTOM_DIR}/{fname}")
                    written.append(f"{CUSTOM_DIR}/{fname}")
        chars = os.path.join(root, *CHARS_DIR.split("/"))
        for folder, _dirs, files in sorted(os.walk(chars)):
            for fname in sorted(files):
                path = os.path.join(folder, fname)
                name = CHARS_DIR + "/" + os.path.relpath(path, chars).replace(os.sep, "/")
                if _allowed(name):
                    zf.write(path, name)
                    written.append(name)
        zf.writestr(MANIFEST, json.dumps({
            "app": APP_ID, "format": FORMAT_VERSION, "created": time.strftime("%Y-%m-%d %H:%M:%S"),
            "files": written,
        }, indent=2))
    os.replace(tmp, dest)
    return written


def read_backup(path: str) -> dict:
    """Revisa el .zip y devuelve su manifest; ValueError si no es una copia de la app."""
    try:
        with zipfile.ZipFile(path) as zf:
            manifest = json.loads(zf.read(MANIFEST).decode("utf-8"))
            names = [n for n in zf.namelist() if n != MANIFEST and not n.endswith("/")]
    except (OSError, KeyError, zipfile.BadZipFile, ValueError) as e:
        raise ValueError("El archivo no es una copia de seguridad de Streamer Hub.") from e
    if manifest.get("app") != APP_ID:
        raise ValueError("El archivo no es una copia de seguridad de Streamer Hub.")
    if int(manifest.get("format", 0)) > FORMAT_VERSION:
        raise ValueError("La copia es de una versión más nueva de la app.")
    bad = [n for n in names if not _allowed(n)]
    if bad:
        raise ValueError(f"La copia tiene archivos que no corresponden: {', '.join(bad[:3])}")
    with zipfile.ZipFile(path) as zf:
        for name in names:
            if name.endswith(".json"):
                try:
                    json.loads(zf.read(name).decode("utf-8"))
                except ValueError as e:
                    raise ValueError(f"{name} está dañado dentro de la copia.") from e
    manifest["files"] = names
    return manifest


def import_backup(path: str, root: str) -> tuple[list[str], str]:
    """Restaura la copia. Devuelve (archivos restaurados, carpeta con lo que había antes)."""
    manifest = read_backup(path)
    stamp = time.strftime("%Y%m%d_%H%M%S")
    previous = os.path.join(root, "_archive", f"antes_de_importar_{stamp}")
    # Lo que se va a pisar se guarda primero
    for name in FILES:
        src = os.path.join(root, *name.split("/"))
        if os.path.isfile(src):
            dst = os.path.join(previous, *name.split("/"))
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copy2(src, dst)
    custom = os.path.join(root, *CUSTOM_DIR.split("/"))
    if os.path.isdir(custom) and os.listdir(custom):
        shutil.copytree(custom, os.path.join(previous, *CUSTOM_DIR.split("/")), dirs_exist_ok=True)
    chars = os.path.join(root, *CHARS_DIR.split("/"))
    if os.path.isdir(chars) and os.listdir(chars):
        shutil.copytree(chars, os.path.join(previous, *CHARS_DIR.split("/")), dirs_exist_ok=True)

    restored = []
    with zipfile.ZipFile(path) as zf:
        for name in manifest["files"]:
            dst = os.path.join(root, *name.split("/"))
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            tmp = dst + ".tmp"
            if name == "hub_settings.json":
                _restore_settings(zf.read(name), dst, tmp)
            else:
                with zf.open(name) as src, open(tmp, "wb") as out:
                    shutil.copyfileobj(src, out)
            os.replace(tmp, dst)
            restored.append(name)
    return restored, previous


def _restore_settings(raw: bytes, dst: str, tmp: str) -> None:
    """Escribe los ajustes de la copia conservando las claves que ya había en esta PC."""
    data = _without_secrets(json.loads(raw.decode("utf-8")))
    try:
        with open(dst, encoding="utf-8") as f:
            current = json.load(f)
        for key in SECRET_KEYS:
            value = get_path(current, key)
            if value is not None:
                set_path(data, key, value)
    except (OSError, ValueError, TypeError):
        pass
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2, ensure_ascii=False)
