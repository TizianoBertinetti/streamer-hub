"""Resumen del stream: lo que pasó en el chat y los eventos desde que se abrió la app (o se reinició).

`SessionStats` solo cuenta (sin Qt): mensajes por plataforma, por usuario y por minuto, y eventos por
tipo. `summary()` arma los números y `as_text()` el resumen para copiar o guardar.
"""
from __future__ import annotations

import time
from collections import Counter

EVENT_NAMES = {"follow": "Follows", "sub": "Subs", "resub": "Resubs", "gift": "Subs regaladas", "bits": "Bits",
               "donation": "Donaciones", "raid": "Raids", "other": "Otros"}
PLATFORM_NAMES = {"kick": "Kick", "tiktok": "TikTok", "twitch": "Twitch", "youtube": "YouTube"}


def span_text(seconds) -> str:
    m = int(seconds) // 60
    return f"{m // 60} h {m % 60:02d} min" if m >= 60 else f"{m} min"


class SessionStats:
    def __init__(self, now=None):
        self.reset(now)

    def reset(self, now=None):
        self.started = now if now is not None else time.time()
        self.messages = 0
        self.by_platform = Counter()
        self.by_user = Counter()            # "plataforma:usuario" -> mensajes
        self.names = {}                     # "plataforma:usuario" -> nombre como lo escribió
        self.per_minute = Counter()         # minuto desde el inicio -> mensajes
        self.events = Counter()             # tipo -> veces
        self.amounts = Counter()            # tipo -> suma de montos (subs regaladas, bits, viewers de raids)
        self.highlights = []                # (hora, texto) de regalos, donaciones y raids

    def add_chat(self, msg, now=None):
        user = str(msg.get("username") or "").strip()
        if not user or msg.get("type") == "reward":
            return
        now = now if now is not None else time.time()
        platform = msg.get("platform", "")
        key = f"{platform}:{user.lower()}"
        self.messages += 1
        self.by_platform[platform] += 1
        self.by_user[key] += 1
        self.names[key] = user
        self.per_minute[int(max(0, now - self.started) // 60)] += 1

    def add_event(self, event, now=None):
        kind = event.get("type") or "other"
        now = now if now is not None else time.time()
        try:
            amount = float(event.get("amount") or 0)
        except (TypeError, ValueError):
            amount = 0.0
        self.events[kind] += 1
        self.amounts[kind] += amount
        if kind in ("gift", "donation", "raid", "bits"):
            who = event.get("username") or "Alguien"
            num = f" ({amount:g})" if amount else ""
            self.highlights.append((now, f"{EVENT_NAMES.get(kind, kind)}: {who}{num}"))
            del self.highlights[:-50]

    def series(self, now=None):
        """Mensajes por minuto, del inicio hasta ahora (para el gráfico)."""
        now = now if now is not None else time.time()
        minutes = int(max(0, now - self.started) // 60) + 1
        return [self.per_minute.get(i, 0) for i in range(minutes)]

    def summary(self, now=None, clips=0):
        now = now if now is not None else time.time()
        series = self.series(now)
        peak = max(range(len(series)), key=series.__getitem__) if any(series) else None
        return {
            "started": self.started, "duration": max(0.0, now - self.started),
            "messages": self.messages, "chatters": len(self.by_user),
            "platforms": [(PLATFORM_NAMES.get(p, p), n) for p, n in self.by_platform.most_common()],
            "top": [(self.names[k], k.split(":", 1)[0], n) for k, n in self.by_user.most_common(10)],
            "peak": None if peak is None else (peak, series[peak]),
            "events": [(EVENT_NAMES.get(k, k), n, self.amounts[k]) for k, n in self.events.most_common()],
            "highlights": list(self.highlights), "clips": clips,
        }

    def as_text(self, now=None, clips=0):
        s = self.summary(now, clips)
        lines = [f"Resumen del stream — {time.strftime('%d/%m/%Y %H:%M', time.localtime(s['started']))}",
                 f"Duración: {span_text(s['duration'])}",
                 f"Mensajes: {s['messages']} de {s['chatters']} personas"]
        if s["platforms"]:
            lines.append("Por plataforma: " + ", ".join(f"{name} {n}" for name, n in s["platforms"]))
        if s["peak"]:
            lines.append(f"Pico del chat: {s['peak'][1]} mensajes en el minuto {s['peak'][0] + 1}")
        if s["clips"]:
            lines.append(f"Clips cortados: {s['clips']}")
        if s["events"]:
            lines += ["", "Eventos:"]
            lines += [f"  {name}: {n}" + (f" (total {amount:g})" if amount else "") for name, n, amount in s["events"]]
        if s["top"]:
            lines += ["", "Los que más escribieron:"]
            lines += [f"  {i}. {name} ({PLATFORM_NAMES.get(p, p)}): {n}" for i, (name, p, n) in enumerate(s["top"], 1)]
        return "\n".join(lines) + "\n"
