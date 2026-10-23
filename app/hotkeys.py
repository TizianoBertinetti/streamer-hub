"""Hotkeys globales de Windows (ctypes + RegisterHotKey) para el Control Deck.

Antes vivía en deck.py (se partió por tamaño: Q-1 de la auditoría v2). deck.py la vuelve a exportar.
"""

from __future__ import annotations

import ctypes
from ctypes import wintypes as wt
import sys
from dataclasses import dataclass
from typing import Any, Callable, Dict, List, Optional, Tuple


# ============================================================================
# 1. PARSEO, NORMALIZACIÓN Y CONSTANTES DE HOTKEYS (WINDOWS API)
# ============================================================================

# Modificadores de RegisterHotKey en Windows
MOD_ALT = 0x0001
MOD_CONTROL = 0x0002
MOD_SHIFT = 0x0004
MOD_WIN = 0x0008
MOD_NOREPEAT = 0x4000  # Windows 7+

# Virtual Key Codes comunes de Windows
VK_TABLE: Dict[str, int] = {
    # Teclas de función F1–F24
    **{f"F{i}": 0x70 + (i - 1) for i in range(1, 25)},
    # Letras A-Z
    **{chr(c): c for c in range(ord("A"), ord("Z") + 1)},
    # Números 0-9 superiores
    **{str(i): ord("0") + i for i in range(10)},
    # Numpad 0-9
    **{f"NUMPAD{i}": 0x60 + i for i in range(10)},
    "NUMPAD_ADD": 0x6B,
    "NUMPAD_SUB": 0x6D,
    "NUMPAD_MUL": 0x6A,
    "NUMPAD_DIV": 0x6F,
    "NUMPAD_DECIMAL": 0x6E,
    # Teclas especiales
    "SPACE": 0x20,
    "ENTER": 0x0D,
    "RETURN": 0x0D,
    "ESC": 0x1B,
    "ESCAPE": 0x1B,
    "TAB": 0x09,
    "BACKSPACE": 0x08,
    "DELETE": 0x2E,
    "DEL": 0x2E,
    "INSERT": 0x2D,
    "INS": 0x2D,
    "HOME": 0x24,
    "END": 0x23,
    "PAGEUP": 0x21,
    "PGUP": 0x21,
    "PAGEDOWN": 0x22,
    "PGDN": 0x22,
    "UP": 0x26,
    "DOWN": 0x28,
    "LEFT": 0x27,
    "RIGHT": 0x28,
    "PAUSE": 0x13,
    "PRINTSCREEN": 0x2C,
    "SNAPSHOT": 0x2C,
}

MOD_NAMES = {
    "ctrl": (MOD_CONTROL, "Ctrl"),
    "control": (MOD_CONTROL, "Ctrl"),
    "alt": (MOD_ALT, "Alt"),
    "shift": (MOD_SHIFT, "Shift"),
    "win": (MOD_WIN, "Win"),
    "windows": (MOD_WIN, "Win"),
}


def normalize_hotkey_string(hotkey_str: Optional[str]) -> str:
    """Normaliza un string de hotkey a formato canónico 'Ctrl+Alt+F10' o lanza ValueError."""
    if not hotkey_str:
        return ""
    parsed = parse_hotkey(hotkey_str)
    return parsed[2] if parsed else ""


def parse_hotkey(hotkey_str: Optional[str]) -> Optional[Tuple[int, int, str]]:
    """Parsea una cadena como 'Ctrl+Shift+F10'.

    Retorna:
        (modifiers_mask, vk_code, canonical_string) o None si está vacío.
    Lanza:
        ValueError si el formato o alguna tecla es inválida.
    """
    if not hotkey_str or not str(hotkey_str).strip():
        return None

    raw = str(hotkey_str).strip()
    parts = [p.strip() for p in raw.split("+") if p.strip()]
    if not parts:
        return None

    mod_mask = 0
    mod_order = []
    seen_mods = set()
    key_name = None

    for part in parts:
        p_lower = part.lower()
        if p_lower in MOD_NAMES:
            flag, canon = MOD_NAMES[p_lower]
            if flag not in seen_mods:
                mod_mask |= flag
                seen_mods.add(flag)
                mod_order.append(canon)
        else:
            if key_name is not None:
                raise ValueError(
                    f"Hotkey inválido '{hotkey_str}': se especificó más de una tecla principal ('{key_name}' y '{part}')"
                )
            key_name = part.upper()

    if not key_name:
        raise ValueError(f"Hotkey inválido '{hotkey_str}': falta la tecla principal (ej. F10, A, Space)")

    # Buscar código VK
    vk = VK_TABLE.get(key_name)
    if vk is None:
        raise ValueError(
            f"Tecla no reconocida '{key_name}'. Soportadas: F1-F24, A-Z, 0-9, Space, Enter, Esc, Delete, etc."
        )

    # Reordenar modificadores canónicamente: Ctrl -> Alt -> Shift -> Win
    ordered_mods = []
    for m_name in ("Ctrl", "Alt", "Shift", "Win"):
        if m_name in mod_order:
            ordered_mods.append(m_name)

    canonical_str = "+".join(ordered_mods + [key_name])
    return (mod_mask, vk, canonical_str)


def find_hotkey_duplicates(hotkeys_map: Dict[Any, str]) -> List[str]:
    """Detecta si hay combinaciones repetidas en un mapa {item_id: hotkey_str}.

    Retorna lista de mensajes de error con los duplicados encontrados.
    """
    seen: Dict[str, List[Any]] = {}
    for item_id, hk in hotkeys_map.items():
        if not hk:
            continue
        try:
            canon = normalize_hotkey_string(hk)
            if canon:
                seen.setdefault(canon, []).append(item_id)
        except ValueError:
            pass

    duplicates = []
    for canon, ids in seen.items():
        if len(ids) > 1:
            duplicates.append(f"Hotkey '{canon}' asignado a múltiples botones: {ids}")
    return duplicates


# ============================================================================
# 2. ESTRUCTURA Y BACKEND DE HOTKEYS (WINDOWS CTYPES / MOCK)
# ============================================================================


class MSG(ctypes.Structure):
    _fields_ = [
        ("hwnd", wt.HWND),
        ("message", wt.UINT),
        ("wParam", wt.WPARAM),
        ("lParam", wt.LPARAM),
        ("time", wt.DWORD),
        ("pt", wt.POINT),
    ]


@dataclass
class HotKeyRegistration:
    hotkey_id: int
    button_id: int
    canonical: str
    mod_mask: int
    vk: int
    status: str  # "ok" | "conflict" | "error"
    error_message: str = ""


class IHotKeyBackend:
    """Interfaz abstracta para registrar/desregistrar hotkeys del SO."""

    def register(self, hotkey_id: int, mod_mask: int, vk: int) -> Tuple[bool, str]:
        raise NotImplementedError

    def unregister(self, hotkey_id: int) -> bool:
        raise NotImplementedError

    def unregister_all(self):
        raise NotImplementedError


class WindowsNativeHotKeyBackend(IHotKeyBackend):
    """Implementación de RegisterHotKey usando ctypes en Windows (sin admin ni librerías extra)."""

    def __init__(self):
        self._user32 = getattr(ctypes.windll, "user32", None) if hasattr(ctypes, "windll") else None
        self._kernel32 = getattr(ctypes.windll, "kernel32", None) if hasattr(ctypes, "windll") else None
        self._registered_ids: set[int] = set()

    def register(self, hotkey_id: int, mod_mask: int, vk: int) -> Tuple[bool, str]:
        if not self._user32:
            return False, "ctypes.windll.user32 no disponible en este sistema operativo"

        flags = mod_mask | MOD_NOREPEAT
        res = self._user32.RegisterHotKey(0, int(hotkey_id), wt.UINT(flags), wt.UINT(vk))
        if res:
            self._registered_ids.add(hotkey_id)
            return True, ""

        err_code = self._kernel32.GetLastError() if self._kernel32 else 0
        if err_code == 1409:
            msg = "Hotkey en conflicto: ya está tomado por otra aplicación en Windows"
        else:
            msg = f"Error registrando hotkey en Windows (código {err_code})"
        return False, msg

    def unregister(self, hotkey_id: int) -> bool:
        if not self._user32:
            return False
        res = self._user32.UnregisterHotKey(0, int(hotkey_id))
        self._registered_ids.discard(hotkey_id)
        return bool(res)

    def unregister_all(self):
        if not self._user32:
            return
        for hid in list(self._registered_ids):
            self._user32.UnregisterHotKey(0, int(hid))
        self._registered_ids.clear()


class MockHotKeyBackend(IHotKeyBackend):
    """Backend simulado para tests unitarios."""

    def __init__(self, simulate_conflict_on: Optional[set[str]] = None):
        self.simulate_conflict_on = simulate_conflict_on or set()
        self.registered: Dict[int, Tuple[int, int]] = {}

    def register(self, hotkey_id: int, mod_mask: int, vk: int) -> Tuple[bool, str]:
        for conf_canon in self.simulate_conflict_on:
            parsed = parse_hotkey(conf_canon)
            if parsed and parsed[0] == mod_mask and parsed[1] == vk:
                return False, f"Hotkey '{conf_canon}' en conflicto simulado"
        self.registered[hotkey_id] = (mod_mask, vk)
        return True, ""

    def unregister(self, hotkey_id: int) -> bool:
        return self.registered.pop(hotkey_id, None) is not None

    def unregister_all(self):
        self.registered.clear()


class GlobalHotKeyManager:
    """Gestiona el mapeo de hotkeys a botones, valida duplicados y registra ante el SO."""

    def __init__(self, backend: Optional[IHotKeyBackend] = None, on_trigger: Optional[Callable[[int], None]] = None):
        self.backend = backend or (WindowsNativeHotKeyBackend() if sys.platform == "win32" else MockHotKeyBackend())
        self.on_trigger = on_trigger
        self.registrations: Dict[int, HotKeyRegistration] = {}  # hotkey_id -> info
        self._button_to_hkid: Dict[int, int] = {}
        self._next_id = 1000

    def sync_buttons(self, buttons: List[Dict[str, Any]]) -> List[str]:
        """Aplica la configuración de hotkeys de los botones.

        Detecta duplicados internos y conflictos del SO.
        Retorna lista de advertencias o errores encontrados.
        """
        self.backend.unregister_all()
        self.registrations.clear()
        self._button_to_hkid.clear()

        # 1. Chequeo de duplicados internos
        button_map = {b.get("id", idx): b.get("hotkey", "") for idx, b in enumerate(buttons)}
        duplicates = find_hotkey_duplicates(button_map)
        warnings = list(duplicates)

        seen_canonicals: set[str] = set()

        for idx, btn in enumerate(buttons):
            btn_id = btn.get("id", idx)
            hk_raw = (btn.get("hotkey") or "").strip()
            if not hk_raw:
                continue

            try:
                parsed = parse_hotkey(hk_raw)
            except ValueError as e:
                warnings.append(f"Botón {btn_id}: {e}")
                continue

            if not parsed:
                continue

            mod_mask, vk, canonical = parsed
            if canonical in seen_canonicals:
                # Ya fue detectado como duplicado
                continue
            seen_canonicals.add(canonical)

            hk_id = self._next_id
            self._next_id += 1

            ok, err_msg = self.backend.register(hk_id, mod_mask, vk)
            reg = HotKeyRegistration(
                hotkey_id=hk_id,
                button_id=btn_id,
                canonical=canonical,
                mod_mask=mod_mask,
                vk=vk,
                status="ok" if ok else "conflict",
                error_message=err_msg,
            )
            self.registrations[hk_id] = reg
            self._button_to_hkid[btn_id] = hk_id

            if not ok:
                warnings.append(f"Botón {btn_id} ('{canonical}'): {err_msg}")

        return warnings

    def handle_native_hotkey(self, hotkey_id: int):
        """Llamado cuando el SO recibe el mensaje WM_HOTKEY con wParam == hotkey_id."""
        reg = self.registrations.get(hotkey_id)
        if reg and self.on_trigger:
            self.on_trigger(reg.button_id)

    def unregister_all(self):
        self.backend.unregister_all()
        self.registrations.clear()
        self._button_to_hkid.clear()
