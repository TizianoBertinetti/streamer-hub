"""VODs de Kick: buscar los mejores momentos de un stream que ya terminó y cortarlos.

Kick guarda de cada VOD:
  el video    una lista HLS con pedazos de 10 s, cada uno con su hora exacta (EXT-X-PROGRAM-DATE-TIME)
  el chat     kick.com/api/v2/channels/<id>/messages?start_time=<hora>: 5 s de chat desde esa hora,
              hasta 25 mensajes, y `cursor` = hora exacta (µs) del último

Leer todo el chat de un stream largo tardaría horas, así que se mide por muestras:
  1. Un pedido cada pocos segundos a lo largo de todo el VOD. Cada uno dice qué tan rápido iba el chat
     (si vinieron los 25 mensajes, cuántos segundos ocuparon).
  2. A la vez se escucha todo el audio (de la versión de 160p, la más liviana) y se mide el volumen
     de la voz segundo a segundo (clip_audio.py): gritos y carcajadas.
  3. Los picos: muestras muy por encima de lo normal de esa parte del stream. Un pico de chat y uno
     de voz que caen juntos son un mismo momento (y vale más).
  4. Alrededor de cada momento se lee el chat entero para ver cuándo arrancó la reacción.
  5. Se bajan solo los pedazos de video de cada momento y se cortan sin recodificar.

Son endpoints que usa la página de Kick, no una API oficial: pueden cambiar.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import statistics
import tempfile
import threading
import time
import urllib.error
from urllib.parse import quote
from bisect import bisect_left, bisect_right
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone

from PySide6.QtCore import QObject, Signal

import clip_audio
import clip_render as render
from clipper import REACTION, SENSITIVITY, Moment, message_weight
from clipper_sources import (
    _EMOTE, clean_slug, cut_segments, http_get, parse_master, parse_media, parse_pdt, pick_variant,
)

VOD_DELAY = 5.0         # lo que tardaba el stream en llegar a la gente que escribía
WINDOW = 5.0            # cada pedido del historial trae 5 s de chat...
PAGE = 25               # ...o 25 mensajes, lo que llegue primero
WORKERS = 8             # pedidos a la vez (Kick aguanta bien 8)
MAX_SAMPLES = 4000      # tope de pedidos para medir un VOD (unos 6 min)
MIN_STEP = 10           # cada cuántos segundos se mide, como mínimo
MIN_RATE = 0.5          # piso de lo normal (mensajes con peso por segundo): un chat muerto no da picos
LOCAL = 600             # lo normal se calcula con ±10 min de stream
APART = 75              # dos momentos del mismo VOD quedan al menos así de separados
FLOOR = {"baja": 2.2, "normal": 1.8, "alta": 1.4}   # cuántas veces lo normal para contar como pico
STRONG = 4.0           # puntaje de un momento fuerte (el chat a 4 veces lo normal, o un grito parecido)
VERY_STRONG = 6.0
BOTH_BONUS = 0.5        # chat y voz juntos: suma la mitad del más flojo de los dos
PAIR_BEFORE, PAIR_AFTER = 25, 10   # un grito hasta 25 s antes (o 10 después) de la reacción del chat
MODES = (("fuertes", "Todos los momentos fuertes"), ("muy_fuertes", "Solo los muy fuertes"),
         (10, "Los 10 mejores"), (20, "Los 20 mejores"), (30, "Los 30 mejores"))
CUT_WORKERS = 3


def combine(chat_peaks, voice_peaks, mode="fuertes"):
    """Junta picos de chat [(hora, veces lo normal, lo normal, primera muestra)] y de voz [(hora,
    dB, primer segundo, lo normal)] en momentos. Devuelve [{"t", "chat", "voice", "score"}] con "t" en
    la hora del video, ordenados por hora y elegidos según `mode` ("fuertes", "muy_fuertes" o cuántos)."""
    cands = []
    used = set()
    for peak in chat_peaks:
        t, ratio, _base, first = peak
        seen = min(first, t) - VOD_DELAY - REACTION + 3        # en la hora del video
        near = [(i, v) for i, v in enumerate(voice_peaks)
                if i not in used and seen - PAIR_BEFORE <= v[0] <= seen + PAIR_AFTER]
        voice = None
        if near:
            i, voice = max(near, key=lambda iv: iv[1][1])
            used.add(i)
        score = ratio
        if voice:
            vs = clip_audio.voice_score(voice[1])
            score = max(ratio, vs) + BOTH_BONUS * min(ratio, vs)
        cands.append({"t": voice[2] + 1 if voice else seen, "chat": peak, "voice": voice, "score": score})
    for i, v in enumerate(voice_peaks):
        if i not in used:
            cands.append({"t": v[2] + 1, "chat": None, "voice": v, "score": clip_audio.voice_score(v[1])})
    if mode == "fuertes":
        pool = [c for c in cands if c["score"] >= STRONG]
    elif mode == "muy_fuertes":
        pool = [c for c in cands if c["score"] >= VERY_STRONG]
    else:
        pool = list(cands)
    chosen = []
    for c in sorted(pool, key=lambda c: c["score"], reverse=True):
        if all(abs(c["t"] - o["t"]) >= 40 for o in chosen):     # que dos clips no muestren lo mismo
            chosen.append(c)
        if isinstance(mode, int) and len(chosen) >= mode:
            break
    return sorted(chosen, key=lambda c: c["t"])

_VOD_LINK = re.compile(r"kick\.com/(?:([\w\-]+)/videos|video)/([0-9a-f]{8}-[0-9a-f\-]{27})", re.I)


def parse_vod_link(text):
    """Link de un VOD -> (canal o "", uuid). Si es solo un canal -> (canal, ""). Si no se entiende -> ("", "")."""
    text = str(text or "").strip()
    m = _VOD_LINK.search(text)
    if m:
        return (m.group(1) or "").lower(), m.group(2).lower()
    return clean_slug(text), ""


def iso(t: float) -> str:
    """Segundos desde 1970 -> "2026-10-07T20:12:52.123Z" (lo que entiende el historial del chat)."""
    d = datetime.fromtimestamp(t, tz=timezone.utc)
    return d.strftime("%Y-%m-%dT%H:%M:%S.") + f"{d.microsecond // 1000:03d}Z"


def _start(text):
    """"2026-10-07 20:12:52" o "2026-10-07T20:12:52+00:00" (UTC) -> segundos desde 1970."""
    text = str(text or "").strip().replace(" ", "T")
    if text and not text.endswith("Z") and "+" not in text[10:]:
        text += "Z"
    return parse_pdt(text)


def _vod(item, channel=None):
    """Un video de la API de Kick -> lo que usa la app."""
    ls = item.get("livestream") or item
    video = item.get("video") or item
    ch = channel or ls.get("channel") or {}
    thumb = item.get("thumbnail") or ls.get("thumbnail") or {}
    return {
        "uuid": str(video.get("uuid") or ""),
        "title": str(ls.get("session_title") or ""),
        "start": _start(ls.get("start_time") or ls.get("created_at")) or 0.0,
        "duration": float(ls.get("duration") or 0) / 1000,
        "source": str(item.get("source") or ""),
        "thumb": str(thumb.get("src") or "") if isinstance(thumb, dict) else str(thumb or ""),
        "live": bool(ls.get("is_live")),
        "views": int(video.get("views") or item.get("views") or 0),
        "channel_id": int(ls.get("channel_id") or ch.get("id") or 0),
        "slug": str(ch.get("slug") or ""),
        "name": str((ch.get("user") or {}).get("username") or ch.get("slug") or ""),
    }


def list_vods(slug):
    """VODs de un canal, del más nuevo al más viejo (sin el que está en vivo)."""
    from clipper_sources import fetch_channel
    slug = clean_slug(slug) or str(slug or "")
    info = fetch_channel(slug)
    channel = {"id": info.get("id"), "slug": slug,
               "user": {"username": (info.get("user") or {}).get("username") or slug}}
    safe_slug = quote(slug, safe="")
    items = json.loads(http_get(f"https://kick.com/api/v2/channels/{safe_slug}/videos").decode("utf-8"))
    vods = [_vod(it, channel) for it in items if isinstance(it, dict)]
    return [v for v in vods if v["source"] and not v["live"] and v["duration"] > 0]


def fetch_vod(uuid):
    item = json.loads(http_get(f"https://kick.com/api/v1/video/{uuid}").decode("utf-8"))
    return _vod(item)


def chat_page(channel_id, t):
    """Chat desde la hora t: ([(hora, usuario, texto)], hora exacta del último o None)."""
    raw = json.loads(http_get(f"https://kick.com/api/v2/channels/{channel_id}/messages?start_time={iso(t)}",
                              timeout=15).decode("utf-8"))
    data = raw.get("data") or {}
    out = []
    for m in data.get("messages") or []:
        if m.get("type", "message") != "message":
            continue
        when = parse_pdt(m.get("created_at"))
        if when is None:
            continue
        user = str((m.get("sender") or {}).get("username") or "")
        out.append((when, user, _EMOTE.sub(r"\1", str(m.get("content") or ""))))
    cursor = data.get("cursor")
    try:
        cursor = int(cursor) / 1e6 if cursor else None
    except (TypeError, ValueError):
        cursor = None
    return out, cursor


def measure(msgs, t, cursor):
    """Una muestra del chat desde t -> (mensajes con peso por segundo, personas distintas)."""
    span = WINDOW
    if len(msgs) >= PAGE and cursor:
        span = min(WINDOW, max(0.5, cursor - t))    # vinieron todos: el chat iba más rápido que esto
    weight = sum(message_weight(x) for _t, _u, x in msgs)
    return weight / span, len({u.lower() for _t, u, _x in msgs})


def find_peaks(samples, count=10, sensitivity="normal"):
    """samples: [(hora, ritmo, personas)] ordenadas. Devuelve [(hora del pico, veces lo normal, lo normal,
    primera muestra alta)] de los `count` picos más fuertes, separados entre sí."""
    samples = [s for s in samples if s[1] is not None]
    if len(samples) < 5:
        return []
    times = [s[0] for s in samples]
    rates = [s[1] for s in samples]
    floor = FLOOR.get(sensitivity, FLOOR["normal"])
    _threshold, min_weight, min_people = SENSITIVITY.get(sensitivity, SENSITIVITY["normal"])
    min_rate = min_weight / 6
    hot = []
    for i, (t, rate, people) in enumerate(samples):
        lo, hi = bisect_left(times, t - LOCAL), bisect_right(times, t + LOCAL)
        base = max(statistics.median(rates[lo:hi]), MIN_RATE)
        ratio = rate / base
        if ratio >= floor and rate >= min_rate and people >= min_people:
            hot.append((t, ratio, base))
    # Muestras altas seguidas son un mismo pico
    groups = []
    step = (times[-1] - times[0]) / max(1, len(times) - 1)
    for t, ratio, base in hot:
        if groups and t - groups[-1]["last"] <= step * 2.5:
            g = groups[-1]
            g["last"] = t
            if ratio > g["ratio"]:
                g.update(t=t, ratio=ratio, base=base)
        else:
            groups.append({"first": t, "last": t, "t": t, "ratio": ratio, "base": base})
    chosen = []
    for g in sorted(groups, key=lambda g: g["ratio"], reverse=True):
        if all(abs(g["t"] - c["t"]) >= APART for c in chosen):
            chosen.append(g)
        if len(chosen) >= count:
            break
    return [(g["t"], round(g["ratio"], 2), g["base"], g["first"]) for g in sorted(chosen, key=lambda g: g["t"])]


def reaction_start(msgs, peak_t, base):
    """Con todo el chat alrededor de un pico: el segundo en que el chat empezó a subir (o None)."""
    if not msgs:
        return None
    buckets = {}
    for t, _u, x in msgs:
        buckets[int(t)] = buckets.get(int(t), 0.0) + message_weight(x)
    secs = range(min(buckets), max(buckets) + 1)

    def window(s):
        return sum(buckets.get(k, 0.0) for k in range(s - 5, s + 1))
    near = [s for s in secs if abs(s - peak_t) <= 15]
    if not near:
        return None
    top = max(near, key=window)
    quiet = base * 6 * 1.4
    s = top
    while s > top - 20 and window(s - 1) >= quiet:
        s -= 1
    return float(s - 1)     # el último segundo tranquilo, como en vivo


class VodJob(QObject):
    """Analiza un VOD y corta sus mejores momentos (en un hilo). Los avisos llegan al hilo principal."""

    status = Signal(str, float)            # texto, avance (0 a 1, -1 sin barra)
    series = Signal(object)                # [ritmo o None] a lo largo del VOD, para el gráfico
    voice_series = Signal(object)          # [dB sobre lo normal o None] a lo largo del VOD
    moment_found = Signal(object)          # Moment
    clip_cut = Signal(object, str, float)  # Moment, archivo, duración
    finished = Signal(bool, str)

    def __init__(self, vod, library, count="fuertes", sensitivity="normal", quality="best", duration=45, after=10,
                 voice=True, parent=None):
        super().__init__(parent)
        self.vod = vod
        self.library = library
        self.count = count          # "fuertes", "muy_fuertes" o cuántos
        self.voice = voice
        self.sensitivity = sensitivity
        self.quality = quality
        self.duration = max(10, int(duration))
        self.after = min(self.duration - 5, max(2, int(after)))
        self.source_id = f"kick:{vod['slug']}"
        self.moments: list[Moment] = []
        self._cancel = threading.Event()
        self._thread = None
        self._over = False
        self._progress = {}         # parte -> avance, para un solo texto
        self._plock = threading.Lock()
        self.tmp = tempfile.mkdtemp(prefix="clipper_vod_")

    @property
    def running(self):
        return self._thread is not None and not self._over

    def start(self):
        self._thread = threading.Thread(target=self._run, daemon=True, name="clipper-vod")
        self._thread.start()

    def cancel(self):
        self._cancel.set()

    def _run(self):
        try:
            ok, msg = self._work()
        except Exception as e:  # noqa: BLE001 - se muestra en la app
            ok, msg = False, f"{type(e).__name__}: {e}"
        shutil.rmtree(self.tmp, ignore_errors=True)
        if self._cancel.is_set():
            ok, msg = False, "Cancelado."
        self._over = True
        self.finished.emit(ok, msg)

    def _work(self):
        vod = self.vod
        self.status.emit("Abriendo el VOD…", -1)
        variants = parse_master(http_get(vod["source"]).decode("utf-8", "replace"), vod["source"])
        variant = pick_variant(variants, self.quality)
        if not variant:
            return False, "El VOD no trae video."
        segments = self._segments(variant)
        if not segments:
            return False, "El VOD no trae la hora de cada pedazo de video."
        start = segments[0]["pdt"]
        end = segments[-1]["pdt"] + segments[-1]["dur"]

        # El chat y la voz se miden a la vez (son servidores distintos de Kick)
        seconds = {}
        listener = None
        if self.voice and render.ffmpeg_bin():
            low = variants[-1]
            low_segs = segments if low is variant else self._segments(low)
            listener = threading.Thread(target=lambda: seconds.update(self._listen(low_segs, start, end)),
                                        daemon=True, name="vod-voz")
            listener.start()
        samples = self._sample(start, end)
        if listener is not None:
            listener.join()
        if self._cancel.is_set():
            return False, ""
        chat_ok = sum(1 for x in samples if x[1] is not None) >= len(samples) * 0.5
        if not chat_ok and not seconds:
            return False, "Kick no devolvió el chat del VOD."
        self.status.emit("Buscando los mejores momentos…", -1)
        chat_peaks = find_peaks(samples, 10 ** 6, self.sensitivity) if chat_ok else []
        voice_peaks = clip_audio.find_voice_peaks(seconds, self.sensitivity) if seconds else []
        picked = combine(chat_peaks, voice_peaks, self.count)
        if not picked:
            return True, "No se encontraron momentos fuertes en este VOD."
        self._refine(picked, start, end)
        if self._cancel.is_set():
            return False, ""
        cut = self._cut_all(segments)
        if self._cancel.is_set():
            return False, ""
        both = sum(1 for c in picked if c["chat"] and c["voice"])
        voice_only = sum(1 for c in picked if c["voice"] and not c["chat"])
        detail = f" ({both} con chat y voz, {voice_only} solo por la voz)" if self.voice and seconds else ""
        return True, f"Listo: {cut} clip(s) de {len(self.moments)} momento(s){detail}."

    def _segments(self, variant):
        segs, _target, _ended = parse_media(http_get(variant["url"], timeout=30).decode("utf-8", "replace"),
                                            variant["url"])
        return [x for x in segs if x["pdt"] is not None]

    def _report(self, part, frac):
        """Un solo texto y una sola barra para el chat y la voz, que avanzan a la vez."""
        with self._plock:
            self._progress[part] = frac
            parts = dict(self._progress)
        names = {"chat": "chat", "voice": "voz"}
        text = " · ".join(f"{names[k]} {int(v * 100)} %" for k, v in parts.items())
        self.status.emit(f"Midiendo… {text}", sum(parts.values()) / len(parts))

    # --- 2. Escuchar la voz de todo el VOD ---
    def _listen(self, segs, start, end):
        points = {}
        lock = threading.Lock()
        done = 0
        last_emit = 0.0
        total = len(segs)
        rel = [None] * max(1, int((end - start) // 30) + 1)    # para el gráfico: lo más fuerte de cada 30 s

        def one(seg):
            if self._cancel.is_set():
                return []
            for attempt in range(3):
                try:
                    data = http_get(seg["uri"], timeout=30)
                    return [(seg["pdt"] + off, db) for off, db in clip_audio.loudness(data)]
                except (OSError, ValueError):
                    if self._cancel.wait(1 + attempt):
                        return []
            return []

        with ThreadPoolExecutor(WORKERS, thread_name_prefix="vod-voz") as pool:
            for got in pool.map(one, segs):
                with lock:
                    for t, db in got:
                        points[t] = db
                done += 1
                now = time.time()
                if now - last_emit > 1.0 or done == total:
                    last_emit = now
                    self._report("voice", done / total)
                if self._cancel.is_set():
                    break
        seconds = clip_audio.per_second(points.items())
        series = clip_audio.excess_series(seconds)
        if series:
            for t, excess, _db in series:
                k = int((t - start) // 30)
                if 0 <= k < len(rel):
                    ex = max(0.0, excess)
                    rel[k] = ex if rel[k] is None else max(rel[k], ex)
            self.voice_series.emit(rel)
        return seconds

    # --- 1. Medir el chat a lo largo de todo el VOD ---
    def _sample(self, start, end):
        step = max(MIN_STEP, (end - start) / MAX_SAMPLES)
        times = []
        t = start
        while t < end - WINDOW:
            times.append(t)
            t += step
        rates = [None] * len(times)
        samples = [(t, None, 0) for t in times]
        done = 0
        last_emit = 0.0
        lock = threading.Lock()

        def one(i):
            if self._cancel.is_set():
                return
            for attempt in range(3):
                try:
                    msgs, cursor = chat_page(self.vod["channel_id"], times[i])
                    rate, people = measure(msgs, times[i], cursor)
                    with lock:
                        rates[i] = rate
                        samples[i] = (times[i], rate, people)
                    return
                except urllib.error.HTTPError as e:
                    if e.code not in (429, 500, 502, 503, 504):
                        return
                except (OSError, ValueError):
                    pass
                self._cancel.wait(1.5 * (attempt + 1))

        with ThreadPoolExecutor(WORKERS, thread_name_prefix="vod-chat") as pool:
            for _ in pool.map(one, range(len(times))):
                done += 1
                now = time.time()
                if now - last_emit > 0.5 or done == len(times):
                    last_emit = now
                    self._report("chat", done / len(times))
                    with lock:
                        self.series.emit(list(rates))
                if self._cancel.is_set():
                    break
        return samples

    # --- 3 y 4. Momentos y cuándo arrancó cada uno ---
    def _refine(self, picked, start, end):
        self.status.emit(f"Leyendo el chat de {len(picked)} momento(s)…", 0.0)
        done = [0]

        def one(c):
            chat, voice = c["chat"], c["voice"]
            at = c["t"]
            msgs = self._chat_between(at + VOD_DELAY - 40, at + VOD_DELAY + REACTION + self.after + 5)
            reasons, label = ["vod"], []
            if chat:
                t, ratio, base, _first = chat
                if not voice:       # sin grito, la hora sale de cuándo arrancó el chat
                    rise = reaction_start(msgs, t, base)
                    if rise is not None:
                        at = rise - VOD_DELAY - REACTION + 3
                reasons.append("chat")
                label.append(f"chat {ratio:.1f}×")
            if voice:
                reasons.append("voice")
                label.append(f"voz +{voice[1]:.0f} dB")
            m = Moment(self.source_id, at, reasons, round(c["score"], 2), " · ".join(label),
                       before=self.duration - self.after, after=self.after, found=time.time())
            if m.start < start:
                m.before = m.t - start
            if m.end > end:
                m.after = max(2.0, end - m.t)
            # El chat que acompaña al clip, en la hora del video
            m.chat = [(round(ct - VOD_DELAY, 1), u, x) for ct, u, x in msgs
                      if m.start <= ct - VOD_DELAY <= m.end + REACTION][-60:]
            m.vod = {"uuid": self.vod["uuid"], "at": round(m.t - start, 1), "title": self.vod["title"]}
            return m

        with ThreadPoolExecutor(WORKERS, thread_name_prefix="vod-peak") as pool:
            for m in pool.map(one, picked):
                if self._cancel.is_set():
                    break
                self.moments.append(m)
                self.moment_found.emit(m)
                done[0] += 1
                self.status.emit(f"Leyendo el chat de cada momento… {done[0]} de {len(picked)}",
                                 done[0] / len(picked))

    def _chat_between(self, t0, t1, max_pages=80):
        """Todo el chat entre dos horas, pidiendo una página tras otra."""
        out = []
        t = t0
        for _ in range(max_pages):
            if t >= t1 or self._cancel.is_set():
                break
            try:
                msgs, cursor = chat_page(self.vod["channel_id"], t)
            except (OSError, ValueError):
                self._cancel.wait(1)
                t += WINDOW
                continue
            out += [m for m in msgs if m[0] < t1]
            t = cursor + 0.001 if len(msgs) >= PAGE and cursor and cursor > t else t + WINDOW
        return out

    # --- 5. Bajar el video de cada momento y cortarlo ---
    def _cut_all(self, segments):
        done = [0, 0]       # cortados, terminados
        lock = threading.Lock()
        total = len(self.moments)

        def one(m):
            if self._cancel.is_set():
                return
            ok = self._cut(m, segments)
            with lock:
                done[0] += 1 if ok else 0
                done[1] += 1
                self.status.emit(f"Cortando clips… {done[1]} de {total}", done[1] / total)

        self.status.emit(f"Cortando clips… 0 de {total}", 0.0)
        with ThreadPoolExecutor(CUT_WORKERS, thread_name_prefix="vod-corte") as pool:
            list(pool.map(one, self.moments))
        return done[0]

    def _cut(self, m: Moment, segments):
        from clipper import clip_id
        need = [s for s in segments if s["pdt"] + s["dur"] > m.start and s["pdt"] < m.end]
        if not need:
            return False
        folder = tempfile.mkdtemp(dir=self.tmp)     # cada clip la suya: dos clips pueden compartir un pedazo
        parts = []
        for s in need:
            path = os.path.join(folder, f"{s['seq']}.ts")
            for attempt in range(3):
                try:
                    data = http_get(s["uri"], timeout=30)
                    with open(path, "wb") as f:
                        f.write(data)
                    break
                except (OSError, ValueError):
                    if self._cancel.wait(1 + attempt):
                        return False
            else:
                return False
            parts.append((s["seq"], s["pdt"], s["dur"], path))
        dest = self.library.path_for(clip_id(m.t) + ".mp4")
        ok, _err = cut_segments(parts, m.start, m.end, dest)
        shutil.rmtree(folder, ignore_errors=True)
        if not ok:
            return False
        length = render.probe(dest).get("duration", 0.0)
        render.make_thumb(dest, os.path.splitext(dest)[0] + ".jpg", at=min(length * 0.6, m.before))
        self.clip_cut.emit(m, dest, float(length or 0))
        return True
