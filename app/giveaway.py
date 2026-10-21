"""Sorteos del chat: se anotan escribiendo una palabra y se saca un ganador al azar.

Se puede limitar a subs, cobrar la entrada en puntos y darles más chances a los subs. El ganador sale
de la lista: volver a sortear elige a otro (para cuando el primero no contesta).
"""
from __future__ import annotations

import random

from PySide6.QtCore import QObject, Signal

from tts import has_permission, is_sub

WHO = (("all", "Todos"), ("subs", "Subs, VIPs y mods"))


class Giveaway(QObject):
    changed = Signal()
    log = Signal(str, bool)
    winner_drawn = Signal(dict)         # {"name", "platform", "tickets"}

    def __init__(self, settings, parent=None, charge=None, say=None, rng=None):
        super().__init__(parent)
        self.settings = settings        # sección "giveaway" de hub_settings (compartida con la UI)
        self.charge = charge or (lambda platform, user, amount: True)   # cobra la entrada en puntos
        self.say = say or (lambda _text: None)
        self.rng = rng or random.Random()
        self.open = False
        self.prize = ""
        self.entries = {}               # "plataforma:usuario" -> {"name", "platform", "tickets"}
        self.winners = []

    @property
    def keyword(self) -> str:
        return str(self.settings.get("keyword") or "!sorteo").strip().lower()

    def start(self, prize=""):
        self.open, self.prize = True, str(prize).strip()
        self.entries, self.winners = {}, []
        cost = int(self.settings.get("cost", 0))
        extra = f" (cuesta {cost} puntos)" if cost > 0 else ""
        what = f" de {self.prize}" if self.prize else ""
        self.log.emit(f"Sorteo{what} abierto: se anotan con «{self.keyword}».", True)
        self.say(f"¡Sorteo{what}! Escribí {self.keyword} para participar{extra}.")
        self.changed.emit()

    def close(self):
        if self.open:
            self.open = False
            self.log.emit(f"Sorteo cerrado con {len(self.entries)} anotados.", True)
            self.changed.emit()

    def clear(self):
        self.open, self.prize, self.entries, self.winners = False, "", {}, []
        self.changed.emit()

    def total_tickets(self) -> int:
        return sum(e["tickets"] for e in self.entries.values())

    def handle_chat(self, data):
        if not self.open or not isinstance(data, dict) or data.get("type") == "reward":
            return
        text = str(data.get("message", "") or "").strip().lower()
        user = str(data.get("username", "")).strip()
        if not user or (text != self.keyword and not text.startswith(self.keyword + " ")):
            return
        platform = str(data.get("platform", ""))
        key = f"{platform}:{user.lower()}"
        badges = data.get("badges")
        if key in self.entries or not has_permission(self.settings.get("who", "all"), badges):
            return
        cost = int(self.settings.get("cost", 0))
        if cost > 0 and not self.charge(platform, user, cost):
            self.log.emit(f"△ @{user} no tiene {cost} puntos para anotarse.", False)
            return
        tickets = max(1, int(self.settings.get("sub_tickets", 1))) if is_sub(badges) else 1
        self.entries[key] = {"name": user, "platform": platform, "tickets": tickets}
        self.changed.emit()

    def draw(self):
        """Saca un ganador (cada anotado pesa según sus chances) y lo quita de la lista."""
        if not self.entries:
            return None
        keys = list(self.entries)
        key = self.rng.choices(keys, weights=[self.entries[k]["tickets"] for k in keys])[0]
        winner = self.entries.pop(key)
        self.open = False
        self.winners.append(winner)
        what = f" de {self.prize}" if self.prize else ""
        self.log.emit(f"Ganó el sorteo{what}: @{winner['name']}.", True)
        self.say(f"¡@{winner['name']} ganó el sorteo{what}!")
        self.winner_drawn.emit(winner)
        self.changed.emit()
        return winner
