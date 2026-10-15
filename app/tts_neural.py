"""Voces neuronales para el texto a voz, con Piper (github.com/OHF-Voice/piper1-gpl).

Suenan mucho más naturales que las de Windows y andan sin internet: cada voz es un archivo que se
baja una vez (de 60 a 110 MB) a %APPDATA%\\Streamer Hub\\voces. Piper es opcional: se instala con un
botón desde la app (pip install piper-tts), como los subtítulos del Clipper.

`NeuralWorker` se comporta como un SapiWorker más de tts.py (mismas señales y métodos): el motor
de TTS no distingue entre una voz de Windows y una neuronal.
"""
from __future__ import annotations

import importlib.util
import os
import shutil
import tempfile
import threading
import urllib.request
import wave

from PySide6.QtCore import QObject, QTimer, QUrl, Signal

REPO = "https://huggingface.co/rhasspy/piper-voices/resolve/main/"
PREFIX = "Neural · "
# clave, nombre en la app, carpeta en el repositorio de voces, tamaño aproximado en MB
CATALOG = (
    ("es_AR-daniela-high", "Daniela (Argentina)", "es/es_AR/daniela/high/", 110),
    ("es_MX-claude-high", "Claude (México)", "es/es_MX/claude/high/", 110),
    ("es_MX-ald-medium", "Ald (México)", "es/es_MX/ald/medium/", 60),
    ("es_ES-davefx-medium", "Dave (España)", "es/es_ES/davefx/medium/", 60),
    ("es_ES-sharvard-medium", "Sharvard (España)", "es/es_ES/sharvard/medium/", 75),
    ("en_US-ryan-high", "Ryan (inglés)", "en/en_US/ryan/high/", 115),
    ("en_US-amy-medium", "Amy (inglés)", "en/en_US/amy/medium/", 60),
    ("pt_BR-faber-medium", "Faber (portugués)", "pt/pt_BR/faber/medium/", 60),
)
BY_KEY = {key: (name, folder, size) for key, name, folder, size in CATALOG}
BY_NAME = {PREFIX + name: key for key, name, _f, _s in CATALOG}


def available() -> bool:
    return importlib.util.find_spec("piper") is not None


def voices_dir() -> str:
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, "Streamer Hub", "voces")


def model_path(key, folder=None) -> str:
    return os.path.join(folder or voices_dir(), key + ".onnx")


def installed(folder=None) -> list[str]:
    """Claves de las voces ya bajadas (el modelo y su .json)."""
    return [key for key, *_ in CATALOG
            if os.path.exists(model_path(key, folder)) and os.path.exists(model_path(key, folder) + ".json")]


def voice_name(key) -> str:
    return PREFIX + BY_KEY[key][0]


def download(key, progress=None, cancel=None, folder=None, opener=urllib.request.urlopen):
    """Baja una voz del catálogo. `progress(fracción)`; `cancel`: threading.Event."""
    name, repo_folder, _size = BY_KEY[key]
    dest = model_path(key, folder)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    for suffix in (".onnx.json", ".onnx"):          # primero el chico: si falla, no se bajó nada grande
        url = REPO + repo_folder + key + suffix
        target = dest[:-len(".onnx")] + suffix
        part = target + ".part"
        req = urllib.request.Request(url, headers={"User-Agent": "StreamerHub"})
        with opener(req, timeout=30) as r, open(part, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            done = 0
            while True:
                if cancel is not None and cancel.is_set():
                    f.close()
                    os.remove(part)
                    raise RuntimeError("Cancelado.")
                chunk = r.read(256 * 1024)
                if not chunk:
                    break
                f.write(chunk)
                done += len(chunk)
                if progress and total and suffix == ".onnx":
                    progress(done / total)
        _move(part, target)
    return name


def _move(src, dest):
    try:
        os.replace(src, dest)
    except OSError:             # carpetas redirigidas a otra unidad: copiar y borrar
        shutil.copyfile(src, dest)
        os.remove(src)


def remove(key, folder=None):
    for suffix in ("", ".json"):
        try:
            os.remove(model_path(key, folder) + suffix)
        except OSError:
            pass


def rate_to_length(rate) -> float:
    """Velocidad de SAPI (-10 lento … 10 rápido) -> cuánto estira Piper cada sonido."""
    return min(1.6, max(0.5, 1.0 - int(rate) * 0.05))


_models = {}
_models_lock = threading.Lock()


def synthesize(key, text, dest, rate=0, folder=None):
    """Escribe en `dest` (.wav) el texto dicho por la voz. Tarda: correr en un hilo."""
    from piper import PiperVoice, SynthesisConfig
    with _models_lock:
        voice = _models.get(key)
        if voice is None:
            voice = _models[key] = PiperVoice.load(model_path(key, folder))
    with wave.open(dest, "wb") as wav:
        voice.synthesize_wav(text, wav, syn_config=SynthesisConfig(length_scale=rate_to_length(rate)))
    return dest


class NeuralWorker(QObject):
    """Las voces neuronales, con la misma cara que un SapiWorker de tts.py."""

    voices_listed = Signal(str, list, list)     # arch, voces, salidas de audio
    ready = Signal()
    finished_job = Signal(bool, str)            # ok, mensaje de error
    crashed = Signal(str)
    _synth_done = Signal(int, str, str)         # trabajo, archivo, error

    arch = "neural"
    ext = ".wav"

    def __init__(self, parent=None, folder=None):
        super().__init__(parent)
        self.folder = folder
        self.is_ready = False
        self.busy = False
        self._job = 0
        self._volume, self._output, self._speed = 100, "", 1.0
        self._player = None
        self._audio = None
        self._tmp = tempfile.mkdtemp(prefix="tts_neural_")
        self._synth_done.connect(self._play)

    def start(self):
        self.is_ready = True
        QTimer.singleShot(0, self.refresh)

    def refresh(self):
        """Avisa qué voces hay (al arrancar y cada vez que se baja o se borra una)."""
        names = [voice_name(k) for k in installed(self.folder)] if available() else []
        self.voices_listed.emit(self.arch, names, [])
        self.ready.emit()

    def _synthesize(self, voice, text, dest, rate):
        """Arma el audio en `dest`. Devuelve a qué velocidad reproducirlo (1 = como salió)."""
        synthesize(BY_NAME.get(voice, ""), text, dest, rate, self.folder)
        return 1.0

    def speak(self, voice, text, volume=100, rate=0, output=""):
        self.busy = True
        self._job += 1
        job = self._job
        self._volume, self._output = int(volume), output
        dest = os.path.join(self._tmp, f"{job}{self.ext}")

        def work():
            try:
                self._speed = self._synthesize(voice, text, dest, rate)
                self._synth_done.emit(job, dest, "")
            except Exception as e:  # noqa: BLE001 - se muestra en el registro del TTS
                self._synth_done.emit(job, "", f"{type(e).__name__}: {e}")
        threading.Thread(target=work, daemon=True, name="tts-neural").start()

    def _play(self, job, path, error):
        if job != self._job or not self.busy:       # se omitió mientras se armaba el audio
            return
        if error:
            self._finish(False, error)
            return
        from PySide6.QtMultimedia import QAudioOutput, QMediaDevices, QMediaPlayer
        if self._player is None:
            self._player = QMediaPlayer(self)
            self._audio = QAudioOutput(self)
            self._player.setAudioOutput(self._audio)
            self._player.mediaStatusChanged.connect(self._on_status)
            self._player.errorOccurred.connect(lambda _e, msg: self.busy and self._finish(False, msg))
        device = next((d for d in QMediaDevices.audioOutputs() if self._output and (
            d.description() == self._output or self._output.startswith(d.description())
            or d.description().startswith(self._output))), QMediaDevices.defaultAudioOutput())
        self._audio.setDevice(device)
        self._audio.setVolume(max(0.0, min(1.0, self._volume / 100)))
        self._player.setSource(QUrl.fromLocalFile(path))
        self._player.setPlaybackRate(self._speed)
        self._player.play()

    def _on_status(self, status):
        from PySide6.QtMultimedia import QMediaPlayer
        if status == QMediaPlayer.EndOfMedia and self.busy:
            self._finish(True, "")

    def _finish(self, ok, error):
        self.busy = False
        if self._player is not None:
            self._player.setSource(QUrl())          # suelta el archivo para poder borrarlo
        try:
            os.remove(os.path.join(self._tmp, f"{self._job}{self.ext}"))
        except OSError:
            pass
        self.finished_job.emit(ok, error)

    def skip(self):
        if not self.busy:
            return
        if self._player is not None:
            self._player.stop()
        self._finish(False, "omitido")

    def shutdown(self):
        self.busy = False
        self._job += 1
        if self._player is not None:
            self._player.stop()
