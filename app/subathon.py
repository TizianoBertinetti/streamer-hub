"""Extensible (subathon): un contador que arranca con un tiempo base y que los eventos del stream alargan.

Cada follow, sub, sub regalada, raid o canje de puntos de Kick suma los segundos que se configuren.
Un follow suma una sola vez por extensible: si alguien deja de seguir y vuelve a seguir, no agrega
tiempo (se recuerda «plataforma:usuario» de cada uno que ya sumó, hasta que se empiece otro extensible).

El contador corre con el reloj de Windows: si la app se cierra en medio del extensible, al abrirla el
tiempo siguió bajando, como el directo. El estado va en `subathon.json` (aparte de hub_settings.json).
"""
from __future__ import annotations

import json
import os
import time

from hub_paths import ROOT
from PySide6.QtCore import QObject, QTimer, Signal

SUBATHON_PATH = os.path.join(ROOT, "subathon.json")
STATES = ("idle", "running", "paused", "ended")
# Tipo de alerta -> ajuste con los segundos que suma (las subs regaladas se multiplican por la cantidad)
EVENT_KEYS = {"follow": "follow", "sub": "sub", "resub": "sub", "gift": "gift", "raid": "raid"}
EVENT_NAMES = {"follow": "follow", "sub": "sub", "resub": "resub", "gift": "sub regalada", "raid": "raid"}


def fmt_time(seconds: float) -> str:
    """3725 -> «1:02:05»; menos de una hora -> «02:05»."""
    s = max(0, int(seconds + 0.999))   # redondeo hacia arriba: «00:01» hasta que llega a cero
    h, rest = divmod(s, 3600)
    m, s = divmod(rest, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m:02d}:{s:02d}"


def fmt_amount(seconds: int) -> str:
    """90 -> «1 min 30 s»; 3600 -> «1 h»."""
    seconds = int(seconds)
    sign = "-" if seconds < 0 else ""
    h, rest = divmod(abs(seconds), 3600)
    m, s = divmod(rest, 60)
    parts = [f"{h} h"] * bool(h) + [f"{m} min"] * bool(m) + [f"{s} s"] * bool(s)
    return sign + (" ".join(parts) or "0 s")


class SubathonEngine(QObject):
    changed = Signal()            # cambió el estado o el tiempo (no se emite en cada segundo)
    added = Signal(int, str)      # segundos sumados y por qué (para el registro y el overlay)
    log = Signal(str, bool)       # texto, ok

    def __init__(self, settings, path=None, parent=None, clock=time.time):
        super().__init__(parent)
        self.settings = settings          # sección "subathon" de hub_settings (compartida con la UI)
        self.path = path or SUBATHON_PATH
        self.clock = clock
        self.state = "idle"
        self._ends_at = 0.0               # con el contador corriendo: hora (epoch) en que llega a cero
        self._remaining = 0.0             # en pausa o terminado: lo que queda
        self.started_at = 0.0
        self.added_total = 0              # segundos sumados por eventos y a mano
        self.counted_follows: set[str] = set()
        self.last = None                  # último agregado: {"id", "seconds", "text"} (el overlay lo anima)
        self._last_id = 0
        self._load()
        self._timer = None

    # --- Tiempo ---
    def remaining(self) -> float:
        if self.state == "running":
            return max(0.0, self._ends_at - self.clock())
        return max(0.0, self._remaining) if self.state == "paused" else 0.0

    @property
    def active(self) -> bool:
        """Hay un extensible en curso (corriendo o en pausa): los eventos suman tiempo."""
        return self.state in ("running", "paused")

    def start(self):
        """Empieza un extensible nuevo con el tiempo base (olvida los follows que ya sumaron)."""
        base = max(1, int(self.settings.get("base_minutes", 120))) * 60
        self.state = "running"
        self.started_at = self.clock()
        self._ends_at = self.started_at + base
        self._remaining = 0.0
        self.added_total = 0
        self.counted_follows = set()
        self.last = None
        self.log.emit(f"○ Extensible iniciado con {fmt_amount(base)}.", True)
        self._commit()

    def pause(self):
        if self.state != "running":
            return
        self._remaining = self.remaining()
        self.state = "paused"
        self.log.emit(f"△ En pausa con {fmt_time(self._remaining)}.", True)
        self._commit()

    def resume(self):
        if self.state != "paused":
            return
        self._ends_at = self.clock() + self._remaining
        self.state = "running"
        self.log.emit("○ Contador reanudado.", True)
        self._commit()

    def toggle_pause(self):
        self.pause() if self.state == "running" else self.resume()

    def reset(self):
        """Termina el extensible y deja el contador en cero (sin borrar los ajustes)."""
        self.state = "idle"
        self._ends_at = self._remaining = 0.0
        self.added_total = 0
        self.counted_follows = set()
        self.last = None
        self.log.emit("Contador reiniciado.", True)
        self._commit()

    def add(self, seconds: int, reason: str = "", manual: bool = False) -> int:
        """Suma (o resta, si es negativo) tiempo al extensible en curso. Devuelve lo que se sumó de verdad:
        con un tope configurado, el contador no pasa de ese tiempo (el tope no frena lo que se suma a mano)."""
        if not self.active or not seconds:
            return 0
        now_left = self.remaining()
        target = max(0.0, now_left + seconds)
        cap = int(self.settings.get("cap_minutes", 0)) * 60
        if cap > 0 and not manual and seconds > 0:
            target = min(target, max(now_left, cap))
        real = round(target - now_left)
        if real == 0:
            if seconds > 0 and reason:
                self.log.emit(f"△ {reason}: no suma, el contador ya está en el tope.", False)
            return 0
        if self.state == "running":
            self._ends_at += real
        else:
            self._remaining += real
        self.added_total += real
        self._last_id += 1
        text = reason or ("Ajuste a mano" if manual else "")
        self.last = {"id": self._last_id, "seconds": real, "text": text}
        self.added.emit(real, text)
        self.log.emit(f"{'○' if real > 0 else '△'} {'+' if real > 0 else ''}{fmt_amount(real)}"
                      f"{' · ' + text if text else ''}", True)
        self._commit()
        return real

    def tick(self):
        """Lo llama un QTimer cada segundo: detecta cuándo el contador llega a cero."""
        if self.state == "running" and self.remaining() <= 0:
            self.state = "ended"
            self._remaining = 0.0
            self.log.emit("○ Terminó el extensible.", True)
            self._commit()

    def start_timer(self):
        if self._timer is None:
            self._timer = QTimer(self)
            self._timer.setInterval(1000)
            self._timer.timeout.connect(self.tick)
        self._timer.start()
        self.tick()

    # --- Eventos del stream ---
    def handle_alert(self, data):
        if not self.active or not isinstance(data, dict):
            return
        kind = data.get("type")
        key = EVENT_KEYS.get(kind)
        platform = str(data.get("platform", "")).strip().lower()
        user = str(data.get("username", "")).strip()
        if not key:
            return
        # En TikTok los «regalos» son regalos virtuales, no subs regaladas
        if kind == "gift" and platform == "tiktok":
            return
        try:
            amount = max(1, int(float(data.get("amount") or 1)))
        except (TypeError, ValueError):
            amount = 1
        seconds = int(self.settings.get(key, 0))
        if kind == "gift":
            seconds *= amount
        elif kind == "raid":
            seconds += int(self.settings.get("raid_viewer", 0)) * amount
        if seconds <= 0:
            return
        if kind == "follow":
            # Sin usuario no se puede saber si ya siguió antes: no suma
            if not user or user == "Alguien":
                return
            who = f"{platform}:{user.lower()}"
            if who in self.counted_follows:
                self.log.emit(f"△ @{user} volvió a seguir: ya había sumado, no agrega tiempo.", False)
                return
            self.counted_follows.add(who)
        name = EVENT_NAMES.get(kind, kind)
        if kind == "gift" and amount > 1:
            name = f"{amount} subs regaladas"
        elif kind == "raid":
            name = f"raid de {amount}"
        self.add(seconds, f"@{user} ({name})" if user and user != "Alguien" else name)

    def handle_chat(self, data):
        """Canjes de puntos de Kick: llegan como mensaje de chat con type «reward» y el título del canje."""
        if not self.active or not isinstance(data, dict) or data.get("type") != "reward":
            return
        title = str(data.get("rewardTitle", "")).strip()
        if not title:
            return
        for reward in self.settings.get("rewards", []):
            if str(reward.get("title", "")).strip().lower() == title.lower():
                seconds = int(reward.get("seconds", 0))
                if seconds > 0:
                    user = str(data.get("username", "")).strip()
                    self.add(seconds, f"@{user} (canje «{title}»)" if user else f"canje «{title}»")
                return

    # --- Overlay ---
    def overlay_state(self) -> dict:
        cfg = self.settings
        return {
            "state": self.state,
            "remaining": round(self.remaining(), 2),
            "running": self.state == "running",
            # Hora en que llega a cero (ms, reloj de la PC): el overlay cuenta con ella y no con «remaining»,
            # así un estado que el servidor guardó hace un rato no muestra tiempo de más
            "ends_at": round(self._ends_at * 1000) if self.state == "running" else 0,
            "added_total": self.added_total,
            "last": self.last if cfg.get("show_added", True) else None,
            "style": cfg.get("style", "paper"),
            "position": cfg.get("position", "top-right"),
            "title": str(cfg.get("title", "Extensible"))[:40],
        }

    # --- Guardado ---
    def _commit(self):
        self._save()
        self.changed.emit()

    def _load(self):
        try:
            with open(self.path, encoding="utf-8") as f:
                data = json.load(f)
        except (OSError, ValueError):
            return
        if not isinstance(data, dict) or data.get("state") not in STATES:
            return
        self.state = data["state"]
        self._ends_at = float(data.get("ends_at", 0) or 0)
        self._remaining = float(data.get("remaining", 0) or 0)
        self.started_at = float(data.get("started_at", 0) or 0)
        self.added_total = int(data.get("added_total", 0) or 0)
        self.counted_follows = {str(x) for x in data.get("counted_follows", []) if isinstance(x, str)}

    def _save(self):
        data = {
            "state": self.state, "ends_at": self._ends_at, "remaining": self._remaining,
            "started_at": self.started_at, "added_total": self.added_total,
            "counted_follows": sorted(self.counted_follows),
        }
        tmp = self.path + ".tmp"
        try:
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(data, f, ensure_ascii=False)
            os.replace(tmp, self.path)
        except OSError as e:
            self.log.emit(f"× No se pudo guardar el extensible: {e}", False)
