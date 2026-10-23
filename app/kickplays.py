"""Kick Plays: el chat juega. Cada comando del chat se convierte en una tecla para el juego.

- Las teclas se mandan con SendInput usando scancodes (los juegos leen scancodes, no letras).
- Seguridad: solo se mandan si la ventana activa contiene el título configurado; si el
  streamer está en otra ventana (OBS, el chat...) no se escribe nada.
- Modos: "anarchy" (cada comando se ejecuta, con límite por segundo y cooldown por usuario)
  y "democracy" (se vota durante unos segundos y se ejecuta el más votado).
"""

from __future__ import annotations

import ctypes
import os
import sys
import time
from ctypes import wintypes as wt

from PySide6.QtCore import QObject, QTimer, Signal

# ---------------------------------------------------------------------------
# Teclas: nombre -> (scancode, extendida)
# ---------------------------------------------------------------------------

_LETTERS = "QWERTYUIOP ASDFGHJKL ZXCVBNM"
_LETTER_CODES = (list(range(0x10, 0x1A)), list(range(0x1E, 0x27)), list(range(0x2C, 0x33)))

KEYS: dict[str, tuple[int, bool]] = {}
for row, codes in zip(_LETTERS.split(), _LETTER_CODES):
    for ch, code in zip(row, codes):
        KEYS[ch] = (code, False)
for i, code in enumerate([0x0B, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A]):
    KEYS[str(i)] = (code, False)
for i, code in enumerate([0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58], start=1):
    KEYS[f"F{i}"] = (code, False)
KEYS.update({
    "SPACE": (0x39, False), "ENTER": (0x1C, False), "ESC": (0x01, False), "TAB": (0x0F, False),
    "BACKSPACE": (0x0E, False), "SHIFT": (0x2A, False), "RSHIFT": (0x36, False),
    "CTRL": (0x1D, False), "RCTRL": (0x1D, True), "ALT": (0x38, False),
    "UP": (0x48, True), "DOWN": (0x50, True), "LEFT": (0x4B, True), "RIGHT": (0x4D, True),
    "INSERT": (0x52, True), "DELETE": (0x53, True), "HOME": (0x47, True), "END": (0x4F, True),
    "PAGEUP": (0x49, True), "PAGEDOWN": (0x51, True),
    "NUM0": (0x52, False), "NUM1": (0x4F, False), "NUM2": (0x50, False), "NUM3": (0x51, False),
    "NUM4": (0x4B, False), "NUM5": (0x4C, False), "NUM6": (0x4D, False), "NUM7": (0x47, False),
    "NUM8": (0x48, False), "NUM9": (0x49, False),
})
KEY_ALIASES = {"ESPACIO": "SPACE", "INTRO": "ENTER", "ESCAPE": "ESC", "ARRIBA": "UP", "ABAJO": "DOWN",
               "IZQUIERDA": "LEFT", "DERECHA": "RIGHT", "CONTROL": "CTRL", "LSHIFT": "SHIFT",
               "LCTRL": "CTRL", "LALT": "ALT", "RETURN": "ENTER", "DEL": "DELETE"}


def parse_keys(text: str) -> list[str]:
    """"Shift+W" -> ["SHIFT", "W"]. Lanza ValueError si alguna tecla no existe."""
    keys = []
    for part in str(text or "").split("+"):
        name = part.strip().upper()
        if not name:
            continue
        name = KEY_ALIASES.get(name, name)
        if name not in KEYS:
            raise ValueError(f"Tecla desconocida: {part.strip()}")
        keys.append(name)
    if not keys:
        raise ValueError("Falta la tecla")
    return keys


# Presets de comandos (comando del chat, teclas, duración en ms)
PRESETS: dict[str, list[dict]] = {
    "GTA San Andreas (a pie)": [
        {"command": "adelante", "keys": "W", "hold_ms": 700},
        {"command": "atras", "keys": "S", "hold_ms": 700},
        {"command": "izquierda", "keys": "A", "hold_ms": 500},
        {"command": "derecha", "keys": "D", "hold_ms": 500},
        {"command": "correr", "keys": "W+SPACE", "hold_ms": 1200},
        {"command": "saltar", "keys": "SHIFT", "hold_ms": 150},
        {"command": "agacharse", "keys": "C", "hold_ms": 150},
        {"command": "auto", "keys": "F", "hold_ms": 150},
        {"command": "arma", "keys": "E", "hold_ms": 100},
    ],
    "Emulador (mGBA / GBA)": [
        {"command": "arriba", "keys": "UP", "hold_ms": 180},
        {"command": "abajo", "keys": "DOWN", "hold_ms": 180},
        {"command": "izquierda", "keys": "LEFT", "hold_ms": 180},
        {"command": "derecha", "keys": "RIGHT", "hold_ms": 180},
        {"command": "a", "keys": "X", "hold_ms": 120},
        {"command": "b", "keys": "Z", "hold_ms": 120},
        {"command": "l", "keys": "A", "hold_ms": 120},
        {"command": "r", "keys": "S", "hold_ms": 120},
        {"command": "start", "keys": "ENTER", "hold_ms": 120},
        {"command": "select", "keys": "BACKSPACE", "hold_ms": 120},
    ],
    "Genérico (WASD)": [
        {"command": "w", "keys": "W", "hold_ms": 500},
        {"command": "a", "keys": "A", "hold_ms": 500},
        {"command": "s", "keys": "S", "hold_ms": 500},
        {"command": "d", "keys": "D", "hold_ms": 500},
        {"command": "saltar", "keys": "SPACE", "hold_ms": 150},
        {"command": "usar", "keys": "E", "hold_ms": 150},
    ],
}


# ---------------------------------------------------------------------------
# Windows: SendInput y ventana activa
# ---------------------------------------------------------------------------

INPUT_KEYBOARD = 1
KEYEVENTF_EXTENDEDKEY = 0x0001
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_SCANCODE = 0x0008


class _KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD),
                ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class _MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD),
                ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class _INPUTUNION(ctypes.Union):
    _fields_ = [("ki", _KEYBDINPUT), ("mi", _MOUSEINPUT)]


class _INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUTUNION)]


# Nunca se mandan teclas a un navegador, aunque el título coincida
BROWSERS = {"chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe",
            "iexplore.exe", "arc.exe"}


class KeyboardBackend:
    """Envía teclas al sistema (Windows). Se puede reemplazar en tests."""

    def __init__(self):
        self._user32 = ctypes.windll.user32 if sys.platform == "win32" else None

    def key(self, name: str, down: bool):
        if not self._user32:
            return
        scan, extended = KEYS[name]
        flags = KEYEVENTF_SCANCODE | (KEYEVENTF_EXTENDEDKEY if extended else 0) | (0 if down else KEYEVENTF_KEYUP)
        inp = _INPUT(type=INPUT_KEYBOARD, u=_INPUTUNION(ki=_KEYBDINPUT(0, scan, flags, 0, 0)))
        self._user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(_INPUT))

    def foreground_title(self) -> str:
        if not self._user32:
            return ""
        hwnd = self._user32.GetForegroundWindow()
        length = self._user32.GetWindowTextLengthW(hwnd)
        buf = ctypes.create_unicode_buffer(length + 1)
        self._user32.GetWindowTextW(hwnd, buf, length + 1)
        return buf.value

    def foreground_process(self) -> str:
        """Nombre del ejecutable de la ventana activa (p. ej. "gta_sa.exe"), en minúsculas."""
        if not self._user32:
            return ""
        pid = wt.DWORD()
        self._user32.GetWindowThreadProcessId(self._user32.GetForegroundWindow(), ctypes.byref(pid))
        kernel32 = ctypes.windll.kernel32
        handle = kernel32.OpenProcess(0x1000, False, pid.value)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return ""
        try:
            size = wt.DWORD(1024)
            buf = ctypes.create_unicode_buffer(size.value)
            if not kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size)):
                return ""
            return os.path.basename(buf.value).lower()
        finally:
            kernel32.CloseHandle(handle)


# ---------------------------------------------------------------------------
# Motor
# ---------------------------------------------------------------------------

class KickPlaysEngine(QObject):
    executed = Signal(dict)       # {"user", "platform", "command", "keys", "votes"?}
    votes_changed = Signal(dict)  # democracia: {comando: votos}, segundos restantes
    log = Signal(str, bool)

    def __init__(self, settings: dict, backend: KeyboardBackend | None = None, parent=None):
        super().__init__(parent)
        self.settings = settings
        if self.settings.get("commands") is None:
            preset = PRESETS.get(self.settings.get("preset", ""), PRESETS["GTA San Andreas (a pie)"])
            self.settings["commands"] = [dict(c) for c in preset]
        self.backend = backend or KeyboardBackend()
        self._last_by_user: dict[str, float] = {}
        self._recent: list[float] = []
        self._held: dict[str, int] = {}     # tecla -> cuántos comandos la mantienen apretada
        self._votes: dict[str, set[str]] = {}
        self._window_warned_at = 0.0
        self.vote_left = 0

        self._vote_timer = QTimer(self)
        self._vote_timer.setInterval(1000)
        self._vote_timer.timeout.connect(self._vote_tick)

    # --- Configuración ---
    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", False))

    def set_enabled(self, value: bool):
        self.settings["enabled"] = bool(value)
        if not value:
            self.release_all()
            self._vote_timer.stop()
            self._votes = {}
        elif self.settings.get("mode") == "democracy":
            self._restart_vote()
        self.log.emit("Kick Plays activado." if value else "Kick Plays apagado.", True)

    def set_mode(self, mode: str):
        self.settings["mode"] = mode
        self._votes = {}
        if self.enabled and mode == "democracy":
            self._restart_vote()
        else:
            self._vote_timer.stop()
            self.votes_changed.emit({"votes": {}, "left": 0})

    def commands(self) -> dict[str, dict]:
        out = {}
        for c in self.settings.get("commands") or []:
            name = str(c.get("command", "")).strip().lower()
            if name:
                out[name] = c
        return out

    # --- Chat ---
    def handle_chat(self, data: dict):
        if not self.enabled or not isinstance(data, dict):
            return
        platform = str(data.get("platform", ""))
        if not (self.settings.get("platforms") or {}).get(platform, True):
            return
        text = str(data.get("message", "")).strip().lower()
        prefix = str(self.settings.get("prefix", "") or "").strip().lower()
        if prefix:
            if not text.startswith(prefix):
                return
            text = text[len(prefix):].strip()
        cmd = self.commands().get(text)
        if cmd is None:
            return
        user = str(data.get("username", "")) or "?"
        if self.settings.get("mode") == "democracy":
            for voters in self._votes.values():
                voters.discard(f"{platform}:{user.lower()}")
            self._votes.setdefault(text, set()).add(f"{platform}:{user.lower()}")
            self._emit_votes()
            return
        self._anarchy(text, cmd, user, platform)

    def _anarchy(self, text: str, cmd: dict, user: str, platform: str):
        now = time.monotonic()
        key = f"{platform}:{user.lower()}"
        cooldown = float(self.settings.get("user_cooldown", 2))
        if now - self._last_by_user.get(key, -1e9) < cooldown:
            return
        per_sec = max(1, int(self.settings.get("max_per_second", 4)))
        self._recent = [t for t in self._recent if now - t < 1.0]
        if len(self._recent) >= per_sec:
            return
        if self.press(cmd):
            self._last_by_user[key] = now
            self._recent.append(now)
            self._prune_last_by_user(now, cooldown)
            self.executed.emit({"user": user, "platform": platform, "command": text, "keys": cmd.get("keys", "")})

    def _prune_last_by_user(self, now: float | None = None, cooldown: float | None = None):
        """C-14: poda entradas vencidas respecto al cooldown y limita a las últimas 1000."""
        if now is None:
            now = time.monotonic()
        if cooldown is None:
            cooldown = float(self.settings.get("user_cooldown", 2))
        cutoff = now - max(cooldown, 0.0)
        self._last_by_user = {k: t for k, t in self._last_by_user.items() if t > cutoff}
        if len(self._last_by_user) > 1000:
            old_keys = sorted(self._last_by_user, key=self._last_by_user.get)[:-1000]
            for old_k in old_keys:
                del self._last_by_user[old_k]

    # --- Democracia ---
    def _restart_vote(self):
        self._votes = {}
        self.vote_left = max(2, int(self.settings.get("vote_seconds", 5)))
        self._vote_timer.start()
        self._emit_votes()

    def _emit_votes(self):
        self.votes_changed.emit({"votes": {k: len(v) for k, v in self._votes.items() if v},
                                 "left": self.vote_left})

    def _vote_tick(self):
        self.vote_left -= 1
        if self.vote_left > 0:
            self._emit_votes()
            return
        tally = {k: len(v) for k, v in self._votes.items() if v}
        if tally:
            winner = max(tally, key=tally.get)
            cmd = self.commands().get(winner)
            if cmd and self.press(cmd):
                self.executed.emit({"user": "Democracia", "platform": "", "command": winner,
                                    "keys": cmd.get("keys", ""), "votes": tally[winner]})
        self._restart_vote()

    # --- Teclado ---
    def window_ok(self) -> bool:
        """La ventana activa es la del juego: por título y, si se detectó, por su ejecutable.

        Solo el título no alcanza: una pestaña del navegador puede llamarse igual que el juego.
        """
        target = str(self.settings.get("window_title", "") or "").strip().lower()
        if not target or target not in self.backend.foreground_title().lower():
            return False
        process = self.backend.foreground_process()
        if process in BROWSERS:
            return False
        expected = str(self.settings.get("window_process", "") or "").strip().lower()
        return not expected or process == expected

    def press(self, cmd: dict) -> bool:
        """Aprieta las teclas del comando y las suelta después de hold_ms."""
        try:
            keys = parse_keys(cmd.get("keys", ""))
        except ValueError as e:
            self.log.emit(f"Comando «{cmd.get('command')}»: {e}", False)
            return False
        if not self.window_ok():
            now = time.monotonic()
            if now - self._window_warned_at > 10:
                self._window_warned_at = now
                target = self.settings.get("window_title") or "(sin configurar)"
                self.log.emit(f"No se mandó: la ventana activa no es la del juego ({target}).", False)
            return False
        for k in keys:
            if self._held.get(k, 0) == 0:
                self.backend.key(k, True)
            self._held[k] = self._held.get(k, 0) + 1
        hold = max(30, min(5000, int(cmd.get("hold_ms", 150))))
        QTimer.singleShot(hold, self, lambda: self._release(keys))
        return True

    def _release(self, keys: list[str]):
        for k in reversed(keys):
            count = self._held.get(k, 0) - 1
            if count <= 0:
                self._held.pop(k, None)
                self.backend.key(k, False)
            else:
                self._held[k] = count

    def release_all(self):
        for k in list(self._held):
            self.backend.key(k, False)
        self._held.clear()
