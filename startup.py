"""Abrir la app sola al iniciar Windows.

Se anota en la clave «Run» del usuario (HKCU), la misma que usan los programas comunes: no pide
permisos de administrador y se ve y se puede apagar desde Administrador de tareas → Inicio.
"""
from __future__ import annotations

import os
import sys

RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
NAME = "StreamerHub"
MINIMIZED = "--minimized"


def command() -> str:
    """Lo que tiene que ejecutar Windows: pythonw (sin consola) con la app, arrancando minimizada."""
    exe = sys.executable
    folder, name = os.path.split(exe)
    if name.lower() == "python.exe" and os.path.exists(os.path.join(folder, "pythonw.exe")):
        exe = os.path.join(folder, "pythonw.exe")
    script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "streamer_hub.pyw")
    return f'"{exe}" "{script}" {MINIMIZED}'


def is_enabled(key=RUN_KEY, name=NAME) -> bool:
    if sys.platform != "win32":
        return False
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
            winreg.QueryValueEx(k, name)
        return True
    except OSError:
        return False


def set_enabled(on: bool, key=RUN_KEY, name=NAME, cmd=None) -> bool:
    """Anota o borra el arranque. Devuelve si quedó como se pidió."""
    if sys.platform != "win32":
        return False
    import winreg
    try:
        with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, key, 0, winreg.KEY_SET_VALUE) as k:
            if on:
                winreg.SetValueEx(k, name, 0, winreg.REG_SZ, cmd or command())
            else:
                try:
                    winreg.DeleteValue(k, name)
                except FileNotFoundError:
                    pass
    except OSError:
        return False
    return is_enabled(key, name) == bool(on)
