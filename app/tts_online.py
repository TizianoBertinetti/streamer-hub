"""Voces en línea para el texto a voz: las que usan otros servicios de stream.

  Streamlabs  las de sus alertas (Amazon Polly). Se pide un link al audio y se baja. No hay que
              instalar nada.
  Microsoft   las voces «Neural» del navegador Edge (leer en voz alta). Microsoft cambia cada tanto
              la firma que pide, así que se usa el paquete `edge-tts`, que la sigue: es opcional y
              se instala con un botón desde la app, como las voces neuronales.

Ninguna pide cuenta, pero el texto de cada mensaje viaja a ese servicio y hace falta internet. Por
eso no viene ninguna activada: se eligen en TTS → Voces (`online_voices` en los ajustes del TTS
guarda las claves).

`OnlineWorker` es un NeuralWorker que arma el audio pidiéndolo afuera: el motor de TTS no las
distingue de las demás voces.
"""
from __future__ import annotations

import importlib.util
import json
import urllib.request

from tts_neural import NeuralWorker

PREFIX = "En línea · "
PROVIDERS = {"edge": "Microsoft", "streamlabs": "Streamlabs"}
# clave, nombre en la app, servicio, voz en el servicio
CATALOG = (
    ("edge-es-AR-Tomas", "Tomás (Argentina)", "edge", "es-AR-TomasNeural"),
    ("edge-es-AR-Elena", "Elena (Argentina)", "edge", "es-AR-ElenaNeural"),
    ("edge-es-MX-Jorge", "Jorge (México)", "edge", "es-MX-JorgeNeural"),
    ("edge-es-MX-Dalia", "Dalia (México)", "edge", "es-MX-DaliaNeural"),
    ("edge-es-ES-Alvaro", "Álvaro (España)", "edge", "es-ES-AlvaroNeural"),
    ("edge-es-ES-Elvira", "Elvira (España)", "edge", "es-ES-ElviraNeural"),
    ("edge-es-US-Alonso", "Alonso (Estados Unidos)", "edge", "es-US-AlonsoNeural"),
    ("edge-es-US-Paloma", "Paloma (Estados Unidos)", "edge", "es-US-PalomaNeural"),
    ("edge-en-US-Guy", "Guy (inglés)", "edge", "en-US-GuyNeural"),
    ("edge-en-US-Aria", "Aria (inglés)", "edge", "en-US-AriaNeural"),
    ("edge-pt-BR-Antonio", "Antonio (portugués)", "edge", "pt-BR-AntonioNeural"),
    ("sl-Miguel", "Miguel (latino)", "streamlabs", "Miguel"),
    ("sl-Penelope", "Penélope (latina)", "streamlabs", "Penelope"),
    ("sl-Lupe", "Lupe (latina)", "streamlabs", "Lupe"),
    ("sl-Mia", "Mia (México)", "streamlabs", "Mia"),
    ("sl-Enrique", "Enrique (España)", "streamlabs", "Enrique"),
    ("sl-Conchita", "Conchita (España)", "streamlabs", "Conchita"),
    ("sl-Lucia", "Lucía (España)", "streamlabs", "Lucia"),
    ("sl-Brian", "Brian (inglés)", "streamlabs", "Brian"),
    ("sl-Joanna", "Joanna (inglés)", "streamlabs", "Joanna"),
    ("sl-Ricardo", "Ricardo (portugués)", "streamlabs", "Ricardo"),
)
BY_KEY = {key: (name, provider, voice) for key, name, provider, voice in CATALOG}
BY_NAME = {PREFIX + name: key for key, name, _p, _v in CATALOG}
TIMEOUT = 15

STREAMLABS_URL = "https://streamlabs.com/polly/speak"
UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 " \
     "Safari/537.36 Edg/143.0.0.0"


def voice_name(key) -> str:
    return PREFIX + BY_KEY[key][0]


def streamlabs_allowed(settings) -> bool:
    """Las de Streamlabs usan un servicio que Streamlabs no ofrece al público (se pide como si fuera su
    página): vienen apagadas. Quien ya las tenía agregadas las sigue usando sin hacer nada."""
    value = settings.get("streamlabs_voices")
    if value is None:
        return any(str(k).startswith("sl-") for k in settings.get("online_voices") or [])
    return bool(value)


def catalog(settings):
    """Las voces que se ofrecen: las de Streamlabs solo si están permitidas."""
    allowed = streamlabs_allowed(settings)
    return [row for row in CATALOG if row[2] != "streamlabs" or allowed]


def enabled_keys(settings) -> list[str]:
    """Las voces elegidas que se pueden usar ahora, en el orden del catálogo."""
    chosen = set(settings.get("online_voices") or [])
    edge_ok = edge_available()
    return [key for key, _n, provider, _v in catalog(settings) if key in chosen and (provider != "edge" or edge_ok)]


def rate_percent(rate) -> int:
    """Velocidad de SAPI (-10 lento … 10 rápido) -> porcentaje de más o de menos."""
    return max(-50, min(100, int(rate) * 8))


# --- Streamlabs ---
def streamlabs_audio_url(voice, text, opener=urllib.request.urlopen) -> str:
    body = json.dumps({"voice": voice, "text": text}).encode("utf-8")
    req = urllib.request.Request(STREAMLABS_URL, data=body, headers={
        "Content-Type": "application/json", "Referer": "https://streamlabs.com", "User-Agent": UA})
    with opener(req, timeout=TIMEOUT) as res:
        data = json.loads(res.read().decode("utf-8", "replace"))
    if not data.get("success") or not data.get("speak_url"):
        raise RuntimeError(str(data.get("message") or data.get("error") or "Streamlabs no devolvió el audio"))
    return data["speak_url"]


def streamlabs(voice, text, dest, opener=urllib.request.urlopen):
    url = streamlabs_audio_url(voice, text, opener)
    with opener(urllib.request.Request(url, headers={"User-Agent": UA}), timeout=TIMEOUT) as res:
        audio = res.read()
    if not audio:
        raise RuntimeError("Streamlabs devolvió un audio vacío")
    with open(dest, "wb") as f:
        f.write(audio)


# --- Microsoft (Edge) ---
def edge_available() -> bool:
    return importlib.util.find_spec("edge_tts") is not None


def edge(voice, text, dest, rate=0):
    import asyncio
    import edge_tts
    asyncio.run(asyncio.wait_for(
        edge_tts.Communicate(text, voice, rate=f"{rate_percent(rate):+d}%").save(dest), TIMEOUT))


def synthesize(key, text, dest, rate=0):
    """Escribe en `dest` (.mp3) el texto dicho por la voz. Usa la red: correr en un hilo."""
    _name, provider, voice = BY_KEY[key]
    if provider == "edge":
        edge(voice, text, dest, rate)
    else:
        streamlabs(voice, text, dest)
    return dest


class OnlineWorker(NeuralWorker):
    """Las voces en línea, con la misma cara que los demás workers de tts.py."""

    arch = "online"
    ext = ".mp3"

    def __init__(self, settings, parent=None):
        super().__init__(parent)
        self.settings = settings        # sección "tts" de los ajustes

    def refresh(self):
        self.voices_listed.emit(self.arch, [voice_name(k) for k in enabled_keys(self.settings)], [])
        self.ready.emit()

    def _synthesize(self, voice, text, dest, rate):
        key = BY_NAME.get(voice, "")
        synthesize(key, text, dest, rate)
        # Las de Streamlabs no aceptan velocidad: se les cambia al reproducir
        return 1.0 if BY_KEY[key][1] == "edge" else 1 + rate_percent(rate) / 100
