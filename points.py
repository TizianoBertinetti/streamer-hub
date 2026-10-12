"""Puntos del canal: se ganan mirando y participando, y se gastan en el casino y los sorteos.

Cada persona es «plataforma:usuario». Los saldos van en `points.json` (aparte de hub_settings.json:
pueden ser miles de personas y cambian todo el tiempo); entra en las copias de seguridad.

Comandos del chat: `!puntos` (ver el saldo) y `!dar <usuario> <cantidad>`. Las respuestas salen por
`say(texto)`, que escribe en el chat si hay una cuenta conectada (MultiChat → Escribir y moderar).
"""
from __future__ import annotations

import json
import os
import time

from PySide6.QtCore import QObject, QTimer, Signal

POINTS_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "points.json")
# Evento de alerta -> ajuste con los puntos que da (los regalos y bits se multiplican por la cantidad)
EVENT_KEYS = {"follow": "follow", "sub": "sub", "resub": "sub", "gift": "gift", "raid": "raid"}


class PointsEngine(QObject):
    changed = Signal()
    log = Signal(str, bool)

    def __init__(self, settings, path=None, parent=None, say=None, clock=time.monotonic):
        super().__init__(parent)
        self.settings = settings          # sección "points" de hub_settings (compartida con la UI)
        self.path = path or POINTS_PATH
        self.say = say or (lambda _text: None)
        self.clock = clock
        self.balances = {}                # "plataforma:usuario" -> {"name", "n"}
        self._last_earn = {}              # clave -> cuándo ganó por última vez por chatear
        self._last_cmd = {}               # clave -> cuándo usó !puntos por última vez
        self._dirty = False
        self.load()
        self._timer = QTimer(self)
        self._timer.setInterval(15000)
        self._timer.timeout.connect(self.save)

    def start_timer(self):
        self._timer.start()

    # --- Lo guardado ---
    def load(self):
        try:
            with open(self.path, encoding="utf-8") as f:
                data = json.load(f)
            self.balances = {k: {"name": str(v.get("name", "")), "n": int(v.get("n", 0))}
                             for k, v in data.items() if isinstance(v, dict)}
        except (OSError, ValueError, AttributeError):
            self.balances = {}

    def save(self):
        if not self._dirty:
            return
        self._dirty = False
        tmp = self.path + ".tmp"
        try:
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(self.balances, f, ensure_ascii=False)
            os.replace(tmp, self.path)
        except OSError:
            self._dirty = True

    # --- Saldos ---
    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", True))

    @property
    def unit(self) -> str:
        return str(self.settings.get("name") or "puntos")

    @staticmethod
    def key(platform, user) -> str:
        return f"{platform}:{str(user).strip().lstrip('@').lower()}"

    def balance(self, platform, user) -> int:
        return self.balances.get(self.key(platform, user), {}).get("n", 0)

    def add(self, platform, user, amount) -> int:
        """Suma (o resta) puntos; el saldo nunca baja de cero. Devuelve el saldo nuevo."""
        user = str(user or "").strip().lstrip("@")
        amount = int(amount)
        if not user or not amount:
            return self.balance(platform, user)
        entry = self.balances.setdefault(self.key(platform, user), {"name": user, "n": 0})
        entry["name"] = user
        entry["n"] = max(0, entry["n"] + amount)
        self._dirty = True
        self.changed.emit()
        return entry["n"]

    def spend(self, platform, user, amount) -> bool:
        """Cobra `amount` si le alcanza. Con 0 o con los puntos apagados, siempre pasa."""
        amount = int(amount)
        if amount <= 0 or not self.enabled:
            return True
        if self.balance(platform, user) < amount:
            return False
        self.add(platform, user, -amount)
        return True

    def find(self, user):
        """Clave de alguien del que solo se sabe el nombre (el que más puntos tiene con ese nombre)."""
        name = str(user or "").strip().lstrip("@").lower()
        hits = [k for k in self.balances if k.split(":", 1)[-1] == name]
        return max(hits, key=lambda k: self.balances[k]["n"]) if hits else None

    def add_by_name(self, user, amount) -> bool:
        key = self.find(user)
        if key is None or not self.enabled:
            return False
        platform, _, _name = key.partition(":")
        self.add(platform, self.balances[key]["name"], amount)
        return True

    def top(self, n=20) -> list:
        rows = sorted(self.balances.values(), key=lambda e: (-e["n"], e["name"].lower()))
        return [(e["name"], e["n"]) for e in rows[:n] if e["n"] > 0]

    def reset(self):
        self.balances = {}
        self._dirty = True
        self.changed.emit()
        self.save()

    def _ignored(self, user) -> bool:
        return str(user or "").strip().lower() in [str(u).strip().lower() for u in self.settings.get("ignore", [])]

    # --- Entradas ---
    def handle_chat(self, data):
        if not self.enabled or not isinstance(data, dict) or data.get("type") == "reward":
            return
        platform, user = str(data.get("platform", "")), str(data.get("username", "")).strip()
        text = str(data.get("message", "") or "").strip()
        if not user or not text or self._ignored(user):
            return
        key, now = self.key(platform, user), self.clock()
        words = text.split()
        cmd = words[0].lower()
        if cmd == str(self.settings.get("command", "!puntos")).lower():
            if now - self._last_cmd.get(key, -1e9) >= 10:        # que no se pueda inundar el chat con respuestas
                self._last_cmd[key] = now
                self.say(f"@{user} tenés {self.balance(platform, user)} {self.unit}.")
            return
        if cmd == str(self.settings.get("give_command", "!dar")).lower():
            self._give(platform, user, words[1:])
            return
        if text.startswith("!"):
            return
        # Chatear da puntos, pero una sola vez cada tanto: mandar más mensajes no suma más
        if now - self._last_earn.get(key, -1e9) >= float(self.settings.get("cooldown", 60)):
            self._last_earn[key] = now
            self.add(platform, user, self.settings.get("per_message", 10))

    def _give(self, platform, user, args):
        try:
            target, amount = str(args[0]).lstrip("@"), int(args[1])
        except (IndexError, ValueError):
            return
        if amount <= 0 or target.lower() == user.lower() or not self.spend(platform, user, amount):
            return
        self.add(platform, target, amount)
        self.log.emit(f"@{user} le dio {amount} {self.unit} a @{target}.", True)
        self.say(f"@{user} le dio {amount} {self.unit} a @{target}.")

    def handle_alert(self, data):
        if not self.enabled or not isinstance(data, dict):
            return
        setting = EVENT_KEYS.get(data.get("type"))
        user = str(data.get("username", "")).strip()
        if not setting or not user or user == "Alguien" or data.get("platform") in ("streamlabs", "streamelements"):
            return
        per = int(self.settings.get(setting, 0))
        try:
            times = max(1, int(float(data.get("amount") or 1))) if data.get("type") == "gift" else 1
        except (TypeError, ValueError):
            times = 1
        if per > 0:
            self.add(str(data.get("platform", "")), user, per * times)
            self.log.emit(f"@{user} ganó {per * times} {self.unit} ({data.get('type')}).", True)
