"""Secretos cifrados con DPAPI de Windows (atados al usuario de Windows que los guardó).

Lo usan la contraseña de OBS (dentro de hub_settings.json) y los archivos de cuentas de
%APPDATA%\\Streamer Hub (kick.json, youtube.json, alert_sources.json). Mismo criterio que
Postulaciones: si otro usuario o otra PC abre el archivo, no lo puede leer y se vuelve a conectar.

Fuera de Windows (tests, Linux) no hay DPAPI: los valores quedan como estaban.
Los archivos viejos en texto plano se leen igual y se cifran la próxima vez que se guardan.
"""

from __future__ import annotations

import base64
import ctypes
import json
import os
import sys

PREFIX = "dpapi:"            # valores sueltos dentro de un JSON
FILE_MAGIC = b"SHDPAPI1\n"   # archivos enteros
_ENTROPY = b"streamer-hub"


class _Blob(ctypes.Structure):
    _fields_ = [("cbData", ctypes.c_uint32), ("pbData", ctypes.POINTER(ctypes.c_char))]


def available() -> bool:
    return sys.platform == "win32"


def _call(fn_name: str, data: bytes) -> bytes:
    crypt32 = ctypes.windll.crypt32
    kernel32 = ctypes.windll.kernel32
    buf = ctypes.create_string_buffer(data, len(data))
    entropy_buf = ctypes.create_string_buffer(_ENTROPY, len(_ENTROPY))
    blob_in = _Blob(len(data), ctypes.cast(buf, ctypes.POINTER(ctypes.c_char)))
    entropy = _Blob(len(_ENTROPY), ctypes.cast(entropy_buf, ctypes.POINTER(ctypes.c_char)))
    blob_out = _Blob()
    ok = getattr(crypt32, fn_name)(ctypes.byref(blob_in), None, ctypes.byref(entropy), None, None,
                                   0x1,  # CRYPTPROTECT_UI_FORBIDDEN
                                   ctypes.byref(blob_out))
    if not ok:
        raise OSError(f"{fn_name} falló ({ctypes.GetLastError()})")
    try:
        return ctypes.string_at(blob_out.pbData, blob_out.cbData)
    finally:
        kernel32.LocalFree(blob_out.pbData)


def protect(data: bytes) -> bytes:
    return _call("CryptProtectData", data) if available() else data


def unprotect(data: bytes) -> bytes:
    return _call("CryptUnprotectData", data) if available() else data


# --- Valores sueltos (la contraseña de OBS en hub_settings.json) ---
def encrypt_value(value: str) -> str:
    """Texto -> "dpapi:<base64>". Vacío queda vacío; sin DPAPI queda igual."""
    if not value or not available() or value.startswith(PREFIX):
        return value
    return PREFIX + base64.b64encode(protect(value.encode("utf-8"))).decode("ascii")


def decrypt_value(value: str) -> str:
    """Al revés. Si no se puede descifrar (otra PC u otro usuario), devuelve vacío."""
    if not isinstance(value, str) or not value.startswith(PREFIX):
        return value
    try:
        return unprotect(base64.b64decode(value[len(PREFIX):])).decode("utf-8")
    except (OSError, ValueError):
        return ""


# --- Archivos JSON enteros (cuentas de Kick, YouTube y alertas externas) ---
def load_json(path: str):
    """Lee un JSON cifrado o en texto plano (de versiones anteriores). Lanza OSError/ValueError."""
    with open(path, "rb") as f:
        raw = f.read()
    if raw.startswith(FILE_MAGIC):
        raw = unprotect(raw[len(FILE_MAGIC):])
    return json.loads(raw.decode("utf-8"))


def save_json(path: str, data) -> None:
    """Escribe cifrado si hay DPAPI; si no, en texto plano como antes. Reemplazo atómico."""
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    raw = json.dumps(data, indent=1).encode("utf-8")
    if available():
        raw = FILE_MAGIC + protect(raw)
    tmp = path + ".tmp"
    with open(tmp, "wb") as f:
        f.write(raw)
    os.replace(tmp, path)
