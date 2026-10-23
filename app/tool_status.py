"""Qué dice el badge de estado de cada herramienta (arriba a la derecha y en Inicio).

«Activo» tiene que querer decir que anda: una herramienta que se ve en OBS no anda sin el servidor
local, y Personajes IA no contesta sin la clave del servicio elegido (U-08 de la auditoría v2).
"""
from __future__ import annotations

# Herramientas con fuente de navegador para OBS: necesitan el servidor local
NEEDS_SERVER = {"alerts", "videoshare", "emotes", "nowplaying", "community", "aichar"}


def tool_status(section: str, settings: dict, server_up: bool) -> tuple[str, str]:
    """(estado, texto) para `set_status`: "ok" | "warn" | "idle"."""
    cfg = settings.get(section, {}) or {}
    if not cfg.get("enabled", True):
        return "idle", "Apagado"
    if section == "aichar":
        provider = cfg.get("provider", "gemini")
        if not str(cfg.get(f"{provider}_key", "") or "").strip():
            return "warn", "Falta la clave"
    if section in NEEDS_SERVER and not server_up:
        return "warn", "Sin servidor"
    return "ok", "Activo"
