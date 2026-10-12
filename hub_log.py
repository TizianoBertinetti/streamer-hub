"""Registro de la app en un archivo: la consola del servidor y los errores de Python.

Queda en `logs/streamer_hub.log` (con la sesión anterior en `.1` cuando pasa de 1 MB), para poder
mirar o mandar lo que pasó después de cerrar la app.
"""
from __future__ import annotations

import os
import sys
import threading
import time
import traceback

LOG_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "logs")
LOG_PATH = os.path.join(LOG_DIR, "streamer_hub.log")
MAX_BYTES = 1_000_000

_lock = threading.Lock()


def write(line: str):
    """Agrega una línea con la hora. Nunca falla: el registro no puede tirar abajo la app."""
    try:
        with _lock:
            os.makedirs(LOG_DIR, exist_ok=True)
            if os.path.exists(LOG_PATH) and os.path.getsize(LOG_PATH) > MAX_BYTES:
                os.replace(LOG_PATH, LOG_PATH + ".1")
            with open(LOG_PATH, "a", encoding="utf-8") as f:
                f.write(f"{time.strftime('%Y-%m-%d %H:%M:%S')}  {line.rstrip()}\n")
    except OSError:
        pass


def start(version: str = ""):
    """Marca el arranque y anota en el registro los errores de Python que nadie atajó."""
    write(f"===== Streamer Hub {version} · Python {sys.version.split()[0]} · {sys.platform} =====")
    previous = sys.excepthook

    def hook(kind, value, tb):
        write("[App] Error sin atajar:\n" + "".join(traceback.format_exception(kind, value, tb)))
        previous(kind, value, tb)
    sys.excepthook = hook

    def thread_hook(args):
        write(f"[App] Error en el hilo {getattr(args.thread, 'name', '?')}:\n"
              + "".join(traceback.format_exception(args.exc_type, args.exc_value, args.exc_traceback)))
    threading.excepthook = thread_hook
