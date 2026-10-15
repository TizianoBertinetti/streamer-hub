"""Picos en la voz: qué tan fuerte suena el stream en las frecuencias de la voz, segundo a segundo.

No separa la voz del juego o de la música: mide el volumen entre 250 y 3500 Hz, donde más se
notan los gritos y las carcajadas (el retumbe de una explosión o los graves de una canción quedan
afuera). Un pico es un tramo que está entre lo más fuerte de todo el stream: bastante por encima de
la mediana de todos los segundos con sonido.

Por qué contra todo el stream y no contra los minutos de alrededor: en un VOD de Spreen de 12 h,
sonar más fuerte que los 5 o 30 minutos de alrededor casi no anticipaba una reacción del chat (como
un momento al azar: una música o una calle ruidosa suben todo un rato). Lo más fuerte del stream
entero sí: +12 dB sobre la mediana salió 5,8 veces por hora y después el chat pasó de 3 veces lo
normal el 42 % de las veces (al azar, el 14 %); +14 dB, 1,1 por hora y el 69 %.

ffmpeg hace la cuenta (filtro astats): unos 0,1 s por cada 10 s de audio.
"""
from __future__ import annotations

import math
import subprocess

import clip_render as render

FRAME = 0.5             # cada medición cubre medio segundo
FLOOR_DB = -90.0        # silencio
SOUND_MIN = -55.0       # por debajo de esto es silencio y no cuenta para lo normal
SMOOTH = 2              # un pico se mide con el promedio de 2 s (un golpe suelto no alcanza)
# Cuántos dB por encima de lo normal del stream (6 dB = el doble de fuerte) para que cuente
EXCESS = {"baja": 13.0, "normal": 12.0, "alta": 11.0}
APART = 45              # dos picos de voz quedan al menos así de separados


def voice_score(excess_db):
    """Puntaje de un pico de voz en la escala del chat (veces lo normal): +12 dB = 4 (fuerte, como el
    chat a 4 veces lo normal), +14 dB = 6 (muy fuerte)."""
    return round(4.0 + (excess_db - 12.0), 2)


_FILTER = (f"aresample=8000,pan=mono|c0=0.5*c0+0.5*c1,highpass=f=250,lowpass=f=3500,"
           f"asetnsamples=n={int(8000 * FRAME)}:p=0,"
           "astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=RMS_level,"
           "ametadata=print:file=-")


def loudness(data: bytes, timeout=30):
    """Video o audio (bytes de un .ts) -> [(segundos desde el inicio, dB)] cada medio segundo."""
    args = [render.ffmpeg_bin(), "-v", "error", "-i", "pipe:0", "-vn", "-af", _FILTER, "-f", "null", "-"]
    try:
        p = subprocess.run(args, input=data, capture_output=True, timeout=timeout, creationflags=render.NO_WINDOW)
    except (OSError, subprocess.TimeoutExpired):
        return []
    return parse_astats(p.stdout.decode("utf-8", "replace"))


def parse_astats(text):
    out = []
    t = None
    for line in text.splitlines():
        if line.startswith("frame:"):
            try:
                t = float(line.rsplit("pts_time:", 1)[1])
            except (IndexError, ValueError):
                t = None
        elif "RMS_level=" in line and t is not None:
            raw = line.split("=", 1)[1].strip()
            try:
                db = float(raw)
            except ValueError:
                db = FLOOR_DB
            if math.isinf(db) or math.isnan(db):
                db = FLOOR_DB
            out.append((t, max(FLOOR_DB, db)))
    return out


def energy_mean(dbs):
    """Promedio de volúmenes en dB (por energía, no por número: un grito pesa lo que tiene que pesar)."""
    dbs = list(dbs)
    if not dbs:
        return FLOOR_DB
    return 10 * math.log10(sum(10 ** (d / 10) for d in dbs) / len(dbs))


def per_second(points):
    """[(hora, dB)] cada medio segundo -> {segundo: dB}."""
    buckets = {}
    for t, db in points:
        buckets.setdefault(int(t), []).append(db)
    return {s: energy_mean(v) for s, v in buckets.items()}


def normal_level(values):
    """Lo normal del stream: la mediana de los segundos con sonido (None si casi no hubo sonido)."""
    sounded = sorted(v for v in values if v > SOUND_MIN)
    if len(sounded) < 30:
        return None
    return sounded[len(sounded) // 2]


def excess_series(seconds):
    """{segundo: dB} -> [(segundo, dB sobre lo normal, dB)] con el promedio de SMOOTH segundos."""
    base = normal_level(seconds.values())
    if base is None:
        return []
    out = []
    for t in sorted(seconds):
        smooth = energy_mean(seconds[k] for k in range(t, t + SMOOTH) if k in seconds)
        out.append((t, smooth - base, smooth))
    return out


def find_voice_peaks(seconds, sensitivity="normal", count=None):
    """seconds: {segundo (hora real): dB}. Devuelve [(hora del pico, dB sobre lo normal, primer segundo
    fuerte, lo normal)] ordenados por hora. `count`: solo los más fuertes."""
    base = normal_level(seconds.values())
    if base is None:
        return []
    need = EXCESS.get(sensitivity, EXCESS["normal"])
    groups = []
    for t, excess, _smooth in excess_series(seconds):
        if excess < need:
            continue
        if groups and t - groups[-1]["last"] <= 2:
            g = groups[-1]
            g["last"] = t
            if excess > g["excess"]:
                g.update(t=t, excess=excess)
        else:
            groups.append({"first": t, "last": t, "t": t, "excess": excess})
    chosen = []
    for g in sorted(groups, key=lambda g: g["excess"], reverse=True):
        if all(abs(g["t"] - c["t"]) >= APART for c in chosen):
            chosen.append(g)
        if count and len(chosen) >= count:
            break
    return [(float(g["t"]), round(g["excess"], 1), float(g["first"]), base)
            for g in sorted(chosen, key=lambda g: g["t"])]


class VoiceDetector:
    """Picos en la voz en vivo: se le pasan los volúmenes de cada pedazo nuevo del stream y avisa cuando
    algo suena entre lo más fuerte de todo lo escuchado. Lo normal sale de un histograma de todo lo
    escuchado (medio dB por casillero), así no guarda horas de datos."""

    WARMUP = 300        # segundos con sonido antes de animarse a disparar (hace falta saber qué es normal)
    MAX_RUN = 6         # un tramo fuerte largo se avisa a los 6 s, sin esperar a que termine
    KEEP = 60           # segundos recientes que se guardan para buscar el pico

    def __init__(self, sensitivity="normal", cooldown=45):
        self.sensitivity = sensitivity
        self.cooldown = cooldown
        self.seconds = {}                     # segundo -> dB (los últimos KEEP)
        self.hist = {}                        # casillero de medio dB -> cuántos segundos
        self.sounded = 0
        self.level = FLOOR_DB                 # lo último medido (para la app)
        self.excess = 0.0
        self._cool_until = 0.0
        self._done = set()

    def normal(self):
        if self.sounded < 30:
            return None
        half, acc = self.sounded / 2, 0
        for b in sorted(self.hist):
            acc += self.hist[b]
            if acc >= half:
                return b / 2
        return None

    def add(self, points):
        """[(hora real, dB)] cada medio segundo."""
        for s, db in per_second(points).items():
            if s in self.seconds:
                continue
            self.seconds[s] = db
            if db > SOUND_MIN:
                b = round(db * 2)
                self.hist[b] = self.hist.get(b, 0) + 1
                self.sounded += 1
        if self.seconds:
            last = max(self.seconds)
            for s in [s for s in self.seconds if s < last - self.KEEP]:
                del self.seconds[s]
            self._done = {s for s in self._done if s >= last - self.KEEP}

    def check(self):
        """Devuelve (hora del pico, dB sobre lo normal, primer segundo fuerte) o None."""
        base = self.normal()
        if base is None or not self.seconds:
            return None
        last = max(self.seconds)
        self.level = self.seconds[last]
        self.excess = self.level - base
        if self.sounded < self.WARMUP:
            return None
        need = EXCESS.get(self.sensitivity, EXCESS["normal"])
        # El último tramo fuerte de los últimos segundos; se avisa cuando terminó (o si ya dura mucho)
        run, ended = [], False
        for s in range(last - 20, last + 1):
            if s in self._done or s < self._cool_until or s not in self.seconds:
                if run:
                    ended = True
                    break
                continue
            smooth = energy_mean(self.seconds[k] for k in range(s, s + SMOOTH) if k in self.seconds)
            if smooth - base >= need:
                run.append((s, smooth - base))
            elif run:
                ended = True
                break
        if not run or (not ended and len(run) < self.MAX_RUN):
            return None
        s, excess = max(run, key=lambda r: r[1])
        # Dónde empezó el grito: el primer segundo que ya suena fuerte por sí solo
        first = next((r for r, _e in run if self.seconds[r] - base >= need * 0.75), run[0][0])
        self._cool_until = s + self.cooldown
        self._done.update(range(run[0][0], run[-1][0] + 1))
        return float(s), round(excess, 1), float(first)
