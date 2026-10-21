"""Clipper: encuentra los mejores momentos de un directo de Kick y los corta en clips.

Fuentes de video (clipper_sources.py):
  Canal de Kick   cualquier canal en vivo: la app guarda los últimos minutos del stream en pedazos
                  de 2 s con su hora exacta y lee el chat del canal.
  Mi stream       el replay buffer de OBS; el chat y las alertas llegan por el servidor de la app.

Qué marca un momento:
  pico de chat    muchos más mensajes que lo normal, risas, "clip", mayúsculas...
  pico en la voz  el stream suena mucho más fuerte que lo normal en las frecuencias de la voz
                  (gritos, carcajadas; clip_audio.py). Solo canales de Kick: el audio sale del video.
  manual          botón de la app, tecla del Deck o !clip en tu chat
  alertas         regalos o donaciones grandes y raids

El chat reacciona tarde (lo que tarda el stream en llegar a la gente más lo que tarda en escribir),
así que cada fuente dice su retraso y el momento se corre hacia atrás antes de cortar.
La lógica no tiene reloj propio: `tick(now)` una vez por segundo (QTimer en la app, a mano en los
tests). El corte de video lo hace la fuente en un hilo aparte (ffmpeg).
"""
from __future__ import annotations

import os
import re
import time
import uuid
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field

from PySide6.QtCore import QObject, QTimer, Signal, Slot

from tts import is_mod, is_sub

REACTION = 2.0          # lo que tarda el chat en escribir después de ver algo
MAX_CLIP = 120          # un clip unido de varios momentos no pasa de esto
SENSITIVITY = {         # pico = mensajes (con peso) de los últimos 6 s contra lo normal
    "baja": (3.2, 10.0, 6),     # (veces lo normal, mínimo de peso en la ventana, personas distintas)
    "normal": (2.5, 7.0, 5),
    "alta": (1.9, 5.0, 3),
}
SENSITIVITY_NAMES = (("baja", "Baja"), ("normal", "Normal"), ("alta", "Alta"))

_LAUGH = re.compile(r"(?:j[ajeiks]){2,}|(?:ha){2,}|\bx+d+\b|\blo+l+\b|lmao|kek|omegalul|\blul\b|icant|"
                    r"💀|😂|🤣", re.I)
_HYPE = re.compile(r"\b(?:no{2,}|wtf|omg|q+u+e+ ?\?*|wo+w|pog\w*|insane|que paso|nashe|bro+)\b|!{2,}|\?{3,}",
                   re.I)
_CLIP = re.compile(r"\bclip\w*|\bklip\w*", re.I)


def message_weight(text: str) -> float:
    """Cuánto pesa un mensaje para el pico: risas, "clip" o gritos pesan más que un saludo."""
    text = str(text or "").strip()
    if not text or text.startswith("!"):
        return 0.0
    w = 1.0
    if _LAUGH.search(text):
        w += 1.0
    if _HYPE.search(text):
        w += 0.5
    if _CLIP.search(text):
        w += 2.0
    letters = [c for c in text if c.isalpha()]
    if len(letters) >= 4 and sum(c.isupper() for c in letters) / len(letters) > 0.7:
        w += 0.5
    return min(w, 3.5)


@dataclass
class Spike:
    start: float        # cuándo empezó a subir el chat
    peak: float         # cuándo estuvo más alto
    score: float        # cuántas veces lo normal


class ChatDetector:
    """Detecta picos de chat comparando los últimos segundos con el ritmo normal del canal."""

    WINDOW = 6
    MIN_BASE = 3.0      # piso del ritmo normal (con peso, por ventana): un chat muerto no dispara por 3 mensajes
    WARMUP = 25         # segundos mirando el chat antes de animarse a disparar
    MAX_SPIKE = 14      # un pico largo se corta acá y sale como momento

    def __init__(self, sensitivity="normal", cooldown=45):
        self.sensitivity = sensitivity
        self.cooldown = cooldown
        self.buckets: dict[int, float] = {}
        self.users: dict[int, set] = {}     # quiénes escribieron en cada segundo
        self.first_t = None
        self.baseline = None
        self.ratio = 0.0
        self.rate = 0.0
        self._spike = None          # [inicio, momento del máximo, máximo]
        self._quiet_since = None    # último segundo con el chat tranquilo
        self._cool_until = 0.0
        self.history = deque(maxlen=90)   # peso por segundo, para el gráfico de la app

    def add(self, text, t: float, weight=None, user=None):
        w = message_weight(text) if weight is None else float(weight)
        if w <= 0:
            return
        if self.first_t is None:
            self.first_t = t
        sec = int(t)
        self.buckets[sec] = self.buckets.get(sec, 0.0) + w
        self.users.setdefault(sec, set()).add(user if user is not None else object())

    def _people(self, now):
        sec = int(now)
        seen = set()
        for s in range(sec - self.WINDOW + 1, sec + 1):
            seen |= self.users.get(s, set())
        return len(seen)

    def _window(self, now):
        sec = int(now)
        return sum(self.buckets.get(s, 0.0) for s in range(sec - self.WINDOW + 1, sec + 1))

    def tick(self, now: float) -> Spike | None:
        sec = int(now)
        for s in [s for s in self.buckets if s < sec - 60]:
            del self.buckets[s]
            self.users.pop(s, None)
        self.history.append(self.buckets.get(sec - 1, 0.0))
        rate = self._window(now)
        self.rate = rate
        if self.first_t is None:
            self.ratio = 0.0
            return None
        if self.baseline is None:
            self.baseline = rate
        threshold, min_rate, min_people = SENSITIVITY.get(self.sensitivity, SENSITIVITY["normal"])
        base = max(self.baseline, self.MIN_BASE)
        self.ratio = rate / base
        warm = now - self.first_t >= self.WARMUP

        if self._spike:
            start, peak_t, peak = self._spike
            if self.ratio > peak:
                self._spike = [start, now, self.ratio]
            if self.ratio < threshold * 0.6 or now - start >= self.MAX_SPIKE:
                start, peak_t, peak = self._spike
                self._spike = None
                self._cool_until = now + self.cooldown
                self._quiet_since = now
                return Spike(start, peak_t, round(peak, 2))
            return None

        if self.ratio < 1.4:
            self._quiet_since = now
        if (warm and now >= self._cool_until and self.ratio >= threshold and rate >= min_rate
                and self._people(now) >= min_people):
            start = self._quiet_since if self._quiet_since is not None else now
            self._spike = [max(start, now - self.WINDOW - 4), now, self.ratio]
            return None
        # El ritmo normal se mueve despacio y no aprende de los picos
        alpha = 1 / 20 if not warm else 1 / 90
        self.baseline += (rate - self.baseline) * alpha
        return None


@dataclass
class Moment:
    source: str
    t: float                    # hora (del video) del momento
    reasons: list
    score: float = 0.0
    label: str = ""
    before: float = 35.0
    after: float = 10.0
    found: float = field(default_factory=time.time)
    id: str = field(default_factory=lambda: uuid.uuid4().hex[:8])
    chat: list = field(default_factory=list)     # (hora en el video, usuario, texto)

    @property
    def start(self):
        return self.t - self.before

    @property
    def end(self):
        return self.t + self.after

    def overlaps(self, other: "Moment", margin=4.0) -> bool:
        return other.source == self.source and other.start <= self.end + margin and other.end >= self.start - margin

    def merge(self, other: "Moment"):
        start = min(self.start, other.start)
        end = min(max(self.end, other.end), start + MAX_CLIP)
        if other.score > self.score:
            self.t, self.score = other.t, other.score
            self.label = other.label or self.label
        self.before, self.after = self.t - start, end - self.t
        for r in other.reasons:
            if r not in self.reasons:
                self.reasons.append(r)


REASON_NAMES = {"chat": "Pico de chat", "manual": "A mano", "command": "!clip", "gift": "Regalo de subs",
                "donation": "Donación", "raid": "Raid", "chaos": "Chaos Mod", "vod": "VOD",
                "voice": "Pico en la voz"}


def clip_id(t=None) -> str:
    return time.strftime("%Y%m%d-%H%M%S", time.localtime(t or time.time())) + "-" + uuid.uuid4().hex[:4]


def default_folder() -> str:
    return os.path.join(os.path.expanduser("~"), "Videos", "Streamer Hub", "Clips")


class ClipperEngine(QObject):
    """Une fuentes, detectores y biblioteca. Las fuentes (clipper_sources.py) implementan:
    `id`, `name`, `live`, `delay` (s), `available_until()` (hasta qué hora del video se puede cortar)
    y `cut(start, end, dest) -> (ok, mensaje)` (corre en un hilo)."""

    changed = Signal()                 # cambió el estado de alguna fuente
    log = Signal(str)
    moment_found = Signal(object)      # Moment
    clip_ready = Signal(dict)          # entrada nueva de la biblioteca
    _cut_done = Signal(object, bool, str, str, float)   # momento, ok, mensaje, archivo, duración

    OWN = "obs"

    def __init__(self, settings, library=None, parent=None, save=None, workers=2):
        super().__init__(parent)
        self.settings = settings
        self.library = library
        self._save = save or (lambda: None)
        self.sources = {}
        self.detectors = {}
        self.voices = {}               # fuente -> clip_audio.VoiceDetector (las que traen audio)
        self.chat = {}                 # fuente -> deque de (t, usuario, texto)
        self.pending: list[Moment] = []
        self.cutting: list[Moment] = []
        self._cmd_cool = {}
        self._pool = ThreadPoolExecutor(max_workers=workers, thread_name_prefix="clipper")
        self._cut_done.connect(self._on_cut_done)
        self._timer = None
        self.vod_job = None            # análisis de un VOD (clip_vod.VodJob), uno a la vez

    def start_timer(self):
        self._timer = QTimer(self)
        self._timer.setInterval(1000)
        self._timer.timeout.connect(lambda: self.tick())
        self._arm()   # arranca solo si ya hay fuentes; add_source lo arranca después

    def _arm(self):
        # El reloj corre solo mientras hay fuentes que vigilar o momentos esperando su corte
        if self._timer is not None and not self._timer.isActive() and (self.sources or self.pending):
            self._timer.start()

    def shutdown(self):
        if self._timer:
            self._timer.stop()
        for src in list(self.sources.values()):
            stop = getattr(src, "stop", None)
            if stop:
                stop()
        if self.vod_job is not None:
            self.vod_job.cancel()
        self._pool.shutdown(wait=False, cancel_futures=True)

    # --- Fuentes ---
    def add_source(self, source):
        self.sources[source.id] = source
        self._arm()
        self.detectors[source.id] = ChatDetector(self.settings.get("sensitivity", "normal"),
                                                 int(self.settings.get("cooldown", 45)))
        self.chat[source.id] = deque(maxlen=300)
        if hasattr(source, "audio"):
            from clip_audio import VoiceDetector
            self.voices[source.id] = VoiceDetector(self.settings.get("sensitivity", "normal"),
                                                   int(self.settings.get("cooldown", 45)))
            source.audio.connect(self._on_source_audio)
        self.changed.emit()

    def remove_source(self, source_id):
        src = self.sources.pop(source_id, None)
        self.detectors.pop(source_id, None)
        self.voices.pop(source_id, None)
        self.chat.pop(source_id, None)
        self.pending = [m for m in self.pending if m.source != source_id]
        if src is not None and getattr(src, "stop", None):
            src.stop()
        self.changed.emit()

    # --- Canales de Kick y tu stream ---
    def watch_channel(self, text, quality=None, save=True):
        """Empieza a vigilar un canal de Kick. Devuelve (fuente, error)."""
        from clipper_sources import KickChannelSource, clean_slug
        slug = clean_slug(text)
        if not slug:
            return None, "Escribí el nombre del canal o su link de Kick."
        if f"kick:{slug}" in self.sources:
            return None, "Ese canal ya está en la lista."
        quality = quality or self.settings.get("quality", "best")
        src = KickChannelSource(slug, quality, keep=int(self.settings.get("buffer", 150)), parent=self)
        src.chat.connect(self._on_source_chat)
        src.event.connect(self._on_source_event)
        src.status_changed.connect(self._on_source_status)
        self.add_source(src)
        src.start()
        if save:
            chans = self.settings.setdefault("channels", [])
            if not any(c.get("slug") == slug for c in chans):
                chans.append({"slug": slug, "quality": quality})
            self._save()
        return src, ""

    def unwatch(self, source_id):
        self.remove_source(source_id)
        if source_id.startswith("kick:"):
            slug = source_id[5:]
            self.settings["channels"] = [c for c in self.settings.get("channels", []) if c.get("slug") != slug]
            self._save()

    def set_own(self, obs, on: bool):
        """Prende o apaga la fuente "Mi stream" (replay buffer de OBS)."""
        from clipper_sources import ObsSource
        self.settings.setdefault("own", {})["enabled"] = bool(on)
        self._save()
        if on and self.OWN not in self.sources and obs is not None:
            src = ObsSource(obs, self.settings["own"], parent=self)
            src.status_changed.connect(self._on_source_status)
            self.add_source(src)
            src.start()
        elif not on and self.OWN in self.sources:
            self.remove_source(self.OWN)

    def restore(self, obs=None):
        """Al abrir la app: borra los clips viejos, vuelve a vigilar los canales guardados y tu stream."""
        if self.library is not None:
            gone = self.library.prune(int(self.settings.get("keep_days", 0) or 0))
            if gone:
                self.log.emit(f"○ Se borraron {gone} clip(s) viejos")
        for ch in list(self.settings.get("channels", [])):
            self.watch_channel(ch.get("slug", ""), ch.get("quality"), save=False)
        if (self.settings.get("own") or {}).get("enabled"):
            self.set_own(obs, True)

    @Slot(str, str, str, float)
    def _on_source_chat(self, source_id, user, text, t):
        self.add_chat(source_id, user, text, t)

    @Slot(str, str, str, float, float)
    def _on_source_event(self, source_id, kind, user, amount, t):
        self.handle_event(source_id, kind, user, amount, t=t)

    @Slot(str, object)
    def _on_source_audio(self, source_id, points):
        det = self.voices.get(source_id)
        if det is not None and self.settings.get("voice", True):
            det.add(points)

    @Slot(str)
    def _on_source_status(self, _source_id):
        self.changed.emit()

    # --- VODs ---
    def scan_vod(self, vod, count=None):
        """Busca los mejores momentos de un VOD (clip_vod.list_vods) y los corta. Devuelve el trabajo,
        o None si ya hay otro VOD analizándose."""
        from clip_vod import VodJob
        if self.library is None or (self.vod_job is not None and self.vod_job.running):
            return None
        s = self.settings
        job = VodJob(vod, self.library, count or s.get("vod_count", "fuertes"), s.get("sensitivity", "normal"),
                     s.get("quality", "best"), s.get("duration", 45), s.get("after", 10),
                     voice=bool(s.get("voice", True)), parent=self)
        job.clip_cut.connect(self._on_vod_clip)
        self.vod_job = job
        self.log.emit(f"○ {vod.get('name') or vod.get('slug')}: analizando el VOD «{vod.get('title', '')}»")
        job.start()
        return job

    @Slot(object, str, float)
    def _on_vod_clip(self, m, path, length):
        job = self.vod_job
        name = (job.vod.get("name") or job.vod.get("slug")) if job else m.source
        entry = self.library.add_clip(path, source=m.source, source_name=name, moment=m, duration=length or None)
        self.library.update(entry["id"], vod=getattr(m, "vod", None))
        self.clip_ready.emit(entry)

    def clip_now(self, source_id=None):
        """Botón o tecla del Deck: marca un momento en una fuente (o en todas las que están en vivo)."""
        ids = [source_id] if source_id else [sid for sid, s in self.sources.items() if getattr(s, "live", False)]
        return [m for m in (self.mark(sid, "manual") for sid in ids) if m]

    def apply_settings(self):
        for det in list(self.detectors.values()) + list(self.voices.values()):
            det.sensitivity = self.settings.get("sensitivity", "normal")
            det.cooldown = int(self.settings.get("cooldown", 45))
        for src in self.sources.values():
            buf = getattr(src, "buffer", None)
            if buf is not None:
                buf.keep = int(self.settings.get("buffer", 150))

    # --- Entradas ---
    def add_chat(self, source_id, user, text, t=None, weight=None):
        """Un mensaje del chat de una fuente (t = hora local en que llegó)."""
        if source_id not in self.sources:
            return
        t = time.time() if t is None else t
        self.chat[source_id].append((t, str(user), str(text)))
        if self.settings.get("auto", True):
            self.detectors[source_id].add(text, t, weight, user=str(user).lower())

    def handle_own_chat(self, data):
        """Chat de tu stream (servidor de la app): alimenta el detector y atiende !clip."""
        own = self.settings.get("own") or {}
        if self.OWN not in self.sources or not isinstance(data, dict) or data.get("type") == "reward":
            return
        user = str(data.get("username", "")).strip()
        text = str(data.get("message", "") or "").strip()
        if not user or not text:
            return
        cmd = str(own.get("command") or "!clip").strip().lower()
        if cmd and text.lower().split(" ")[0] == cmd:
            self._clip_command(user, text[len(cmd):].strip(), data.get("badges"))
            return
        self.add_chat(self.OWN, user, text)

    def _clip_command(self, user, title, badges):
        own = self.settings.get("own") or {}
        perm = own.get("permission", "mods")
        badges = badges or []
        allowed = perm == "all" or is_mod(badges) or (perm == "subs" and is_sub(badges))
        if not allowed:
            return
        now = time.time()
        cool = float(own.get("cooldown", 30))
        if now < self._cmd_cool.get(self.OWN, 0):
            return
        self._cmd_cool[self.OWN] = now + cool
        self.mark(self.OWN, "command", label=title or f"Pedido por {user}", seen_by_chat=True)

    def handle_own_alert(self, data):
        """Alertas de tu stream: regalos y donaciones grandes y raids marcan un momento."""
        own = self.settings.get("own") or {}
        if self.OWN not in self.sources or not isinstance(data, dict) or not own.get("alerts", True):
            return
        self.handle_event(self.OWN, str(data.get("type") or ""), str(data.get("username") or ""),
                          data.get("amount"))

    def handle_event(self, source_id, kind, user="", amount=None, t=None):
        """Regalo de subs, donación o raid en una fuente (de tu stream o de otro canal)."""
        own = self.settings.get("own") or {}
        try:
            amount = float(amount or 1)
        except (TypeError, ValueError):
            amount = 1.0
        if kind == "gift" and amount >= float(own.get("min_gift", 5)):
            label = f"{user} regaló {int(amount)} subs"
        elif kind == "donation" and float(own.get("min_donation", 0)) > 0 and amount >= float(own["min_donation"]):
            label = f"Donación de {user}"
        elif kind == "raid" and own.get("raid", True):
            label = f"Raid de {user}"
        else:
            return
        # La reacción viene después de la alerta: el momento queda unos segundos más adelante
        self.mark(source_id, kind, label=label, offset=5, after_extra=6, t=t)

    def handle_chaos_effect(self, ev):
        own = self.settings.get("own") or {}
        if self.OWN in self.sources and own.get("chaos") and isinstance(ev, dict):
            self.mark(self.OWN, "chaos", label=str(ev.get("name") or "Efecto del Chaos"), offset=3)

    def mark(self, source_id, reason="manual", label="", seen_by_chat=None, offset=0.0, after_extra=0.0,
             score=0.0, t=None):
        """Marca un momento ahora. `seen_by_chat`: lo vio alguien mirando el stream (con retraso)."""
        src = self.sources.get(source_id)
        if src is None:
            return None
        now = time.time() if t is None else t
        if seen_by_chat is None:
            seen_by_chat = reason != "manual" or source_id != self.OWN
        delay = float(getattr(src, "delay", 0) or 0) if seen_by_chat else 0.0
        react = REACTION if reason in ("chat", "command") else (1.0 if seen_by_chat else 0.5)
        at = now - delay - react + offset
        return self._add_moment(source_id, at, reason, label, score, after_extra, now)

    def _add_moment(self, source_id, at, reason, label, score, after_extra=0.0, now=None):
        duration = max(10, int(self.settings.get("duration", 45)))
        after = min(duration - 5, max(2, int(self.settings.get("after", 10)))) + after_extra
        m = Moment(source_id, at, [reason], score, label, before=duration - after + after_extra, after=after,
                   found=now or time.time())
        for other in self.pending:
            if other.overlaps(m):
                other.merge(m)
                self.log.emit(f"○ {self.source_name(source_id)}: el momento se unió con el anterior")
                return other
        self.pending.append(m)
        self._arm()
        self.moment_found.emit(m)
        what = REASON_NAMES.get(reason, reason)
        self.log.emit(f"○ {self.source_name(source_id)}: {what}" + (f" — {label}" if label else ""))
        return m

    def source_name(self, source_id):
        src = self.sources.get(source_id)
        return getattr(src, "name", source_id) if src else source_id

    # --- Reloj ---
    def tick(self, now=None):
        now = time.time() if now is None else now
        if self.settings.get("auto", True):
            for sid, det in self.detectors.items():
                spike = det.tick(now)
                src = self.sources.get(sid)
                if spike and src is not None and getattr(src, "live", False):
                    delay = float(getattr(src, "delay", 0) or 0)
                    self._add_moment(sid, spike.start - delay - REACTION + 3, "chat",
                                     f"{spike.score:.1f}× lo normal", spike.score, now=now)
            if self.settings.get("voice", True):
                from clip_audio import voice_score
                for sid, vdet in self.voices.items():
                    hit = vdet.check()
                    src = self.sources.get(sid)
                    if hit and src is not None and getattr(src, "live", False):
                        _peak, excess, first = hit
                        # El audio ya está en la hora del video: sin retraso ni reacción
                        self._add_moment(sid, first + 1, "voice", f"voz +{excess:.0f} dB",
                                         round(voice_score(excess), 2), now=now)
        else:
            for det in self.detectors.values():
                det.history.append(0.0)
        for m in list(self.pending):
            src = self.sources.get(m.source)
            if src is None:
                self.pending.remove(m)
                continue
            until = src.available_until()
            if until is not None and until >= m.end:
                self.pending.remove(m)
                self._start_cut(src, m)
            elif now - m.found > m.after + 180:
                self.pending.remove(m)
                self.log.emit(f"× {self.source_name(m.source)}: no llegó el video para cortar el momento")
        self.changed.emit()
        if self._timer is not None and not (self.sources or self.pending):
            self._timer.stop()

    # --- Corte ---
    def _start_cut(self, src, m: Moment):
        if self.library is None:
            return
        self.cutting.append(m)
        # El chat que acompaña al clip: lo que se escribió mientras pasaba (corrido por el retraso)
        delay = float(getattr(src, "delay", 0) or 0)
        m.chat = [(round(t - delay, 1), u, x) for t, u, x in self.chat.get(m.source, ())
                  if m.start <= t - delay <= m.end + REACTION][-60:]
        cid = clip_id(m.t)
        dest = self.library.path_for(cid + ".mp4")

        def job():
            length = 0.0
            try:
                ok, msg = src.cut(m.start, m.end, dest)
                if ok:
                    import clip_render
                    length = clip_render.probe(dest).get("duration", 0.0)
                    clip_render.make_thumb(dest, os.path.splitext(dest)[0] + ".jpg", at=min(length * 0.6, m.before))
            except Exception as e:  # noqa: BLE001 - el error se muestra en la app
                ok, msg = False, f"{type(e).__name__}: {e}"
            self._cut_done.emit(m, ok, msg, dest if ok else "", float(length or 0))

        self._pool.submit(job)

    def _on_cut_done(self, m: Moment, ok, msg, path, length):
        if m in self.cutting:
            self.cutting.remove(m)
        if not ok:
            self.log.emit(f"× {self.source_name(m.source)}: no se pudo cortar ({msg})")
            self.changed.emit()
            return
        entry = self.library.add_clip(path, source=m.source, source_name=self.source_name(m.source), moment=m,
                                      duration=length or None)
        self.log.emit(f"○ Clip listo: {entry['name']}")
        self.clip_ready.emit(entry)
        self.changed.emit()
