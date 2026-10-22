"""Micrófono de los Personajes IA: graba lo que decís y lo pasa a texto con faster-whisper (en la compu).

Dos modos: "push" (pulsar para hablar: empezás y terminás con el botón o una tecla del Control Deck)
y "always" (siempre escuchando: corta cada frase por silencio). El audio se toma con QtMultimedia
a 16 kHz mono, que es lo que espera Whisper; si el micrófono no lo da, se convierte acá.
"""
from __future__ import annotations

import threading

from PySide6.QtCore import QObject, Signal

import clip_subs

RATE = 16000
PRE_ROLL = 0.3        # segundos de antes de que arranque la voz (que no se coma la primera sílaba)
SILENCE_END = 0.9     # silencio que corta la frase en "siempre escuchando"
MIN_SPEECH = 0.4
MAX_SPEECH = 15.0


def input_devices():
    """Descripciones de los micrófonos de Windows (para elegir en la interfaz)."""
    try:
        from PySide6.QtMultimedia import QMediaDevices
        return [d.description() for d in QMediaDevices.audioInputs()]
    except ImportError:
        return []


def to_mono16k(data: bytes, fmt):
    """Bytes del micrófono -> float32 mono a 16 kHz."""
    import numpy as np
    from PySide6.QtMultimedia import QAudioFormat
    sf = fmt.sampleFormat()
    if sf == QAudioFormat.Int16:
        samples = np.frombuffer(data, dtype=np.int16).astype(np.float32) / 32768.0
    elif sf == QAudioFormat.Int32:
        samples = np.frombuffer(data, dtype=np.int32).astype(np.float32) / 2147483648.0
    elif sf == QAudioFormat.Float:
        samples = np.frombuffer(data, dtype=np.float32).copy()
    else:  # UInt8
        samples = (np.frombuffer(data, dtype=np.uint8).astype(np.float32) - 128.0) / 128.0
    channels = max(1, fmt.channelCount())
    if channels > 1:
        samples = samples[: len(samples) - len(samples) % channels].reshape(-1, channels).mean(axis=1)
    rate = fmt.sampleRate()
    if rate != RATE and len(samples):
        n = int(len(samples) * RATE / rate)
        samples = np.interp(np.linspace(0, len(samples) - 1, n), np.arange(len(samples)), samples)
    return samples.astype(np.float32)


class MicListener(QObject):
    heard = Signal(str)           # texto reconocido
    level = Signal(float)         # volumen 0..1 (para el vúmetro)
    state_changed = Signal(str)   # "off" | "ready" | "recording" | "transcribing" | "error"
    log = Signal(str)
    _transcribed = Signal(str, str)  # texto, error (desde el hilo de Whisper)

    def __init__(self, settings, parent=None):
        super().__init__(parent)
        self.settings = settings  # sección "aichar" → "mic"
        self.source = None
        self.io = None
        self.fmt = None
        self.state = "off"
        self.muted = False        # mientras habla un personaje (solo en "siempre escuchando")
        self._recording = False
        self._chunks = []
        self._recorded = 0.0      # segundos grabados
        self._quiet = 0.0         # segundos de silencio seguidos
        self._preroll = []
        self._busy = False        # Whisper trabajando
        self._device = None       # micrófono elegido al arrancar (en "push" se abre solo al grabar)
        self._armed = False       # arrancado en algún modo (aunque en "push" esté cerrado)
        self._transcribed.connect(self._on_transcribed)

    @property
    def mode(self):
        return self.settings.get("mode", "off")

    # --- Arranque ---
    def start(self):
        """Prepara el micrófono según el modo. Devuelve un mensaje de error o "".
        En "pulsar para hablar" no se abre hasta que pulsás: Windows no lo muestra en uso todo el tiempo."""
        self.stop()
        if self.mode == "off":
            return ""
        if not clip_subs.available():
            self._set_state("error")
            return "Falta instalar faster-whisper (botón «Instalar» en IA y chat)."
        try:
            from PySide6.QtMultimedia import QAudioFormat, QMediaDevices
        except ImportError:
            self._set_state("error")
            return "Este Python no tiene QtMultimedia."
        wanted = self.settings.get("device", "")
        device = next((d for d in QMediaDevices.audioInputs() if d.description() == wanted), None) \
            or QMediaDevices.defaultAudioInput()
        if device.isNull():
            self._set_state("error")
            return "No se encontró ningún micrófono."
        fmt = QAudioFormat()
        fmt.setSampleRate(RATE)
        fmt.setChannelCount(1)
        fmt.setSampleFormat(QAudioFormat.Int16)
        if not device.isFormatSupported(fmt):
            fmt = device.preferredFormat()
        self.fmt = fmt
        self._device = device
        self._armed = True
        if self.mode == "push":
            self._set_state("ready")
            self.log.emit(f"Micrófono: {device.description()} (se abre solo mientras grabás)")
            return ""
        error = self._open()
        if not error:
            self.log.emit(f"Micrófono: {device.description()}")
        return error

    def _open(self):
        """Abre el micrófono elegido. Devuelve un mensaje de error o ""."""
        if self.source is not None:
            return ""
        from PySide6.QtMultimedia import QAudioSource
        self.source = QAudioSource(self._device, self.fmt, self)
        self.io = self.source.start()
        if self.io is None:
            self.source.deleteLater()
            self.source = None
            self._set_state("error")
            return "No se pudo abrir el micrófono."
        self.io.readyRead.connect(self._read)
        if not self._recording:
            self._set_state("ready")
        return ""

    def _close(self):
        if self.source is not None:
            self.source.stop()
            self.source.deleteLater()
        self.source = None
        self.io = None

    def stop(self):
        self._close()
        self._device = None
        self._armed = False
        self._recording = False
        self._chunks = []
        self._set_state("off")

    # --- Pulsar para hablar ---
    def push_start(self):
        if not self._armed or self.mode != "push" or self._busy:
            return False
        error = self._open()
        if error:
            self.log.emit(error)
            return False
        self._begin()
        return True

    def push_stop(self):
        if self._recording:
            self._end()

    def toggle_push(self):
        """Para el Control Deck: una tecla empieza a grabar y la siguiente lo manda."""
        if self._recording:
            self.push_stop()
            return False
        return self.push_start()

    # --- Audio ---
    def _read(self):
        if self.io is None:
            return
        data = bytes(self.io.readAll())
        if not data:
            return
        samples = to_mono16k(data, self.fmt)
        if not len(samples):
            return
        rms = float((samples ** 2).mean() ** 0.5)
        self.level.emit(min(1.0, rms * 8))
        seconds = len(samples) / RATE
        if self._recording:
            self._chunks.append(samples)
            self._recorded += seconds
        if self.mode != "always" or self._busy:
            if self._recording and self._recorded >= MAX_SPEECH * 2:
                self._end()  # pulsar para hablar sin soltar: corta igual a los 30 s
            return
        if self.muted:
            if self._recording:
                self._recording = False
                self._chunks = []
                self._set_state("ready")
            return
        loud = rms >= float(self.settings.get("threshold", 4)) / 200.0
        if not self._recording:
            self._preroll.append(samples)
            while sum(len(c) for c in self._preroll) > PRE_ROLL * RATE:
                self._preroll.pop(0)
            if loud:
                self._begin(self._preroll)
                self._preroll = []
            return
        self._quiet = 0.0 if loud else self._quiet + seconds
        if self._quiet >= SILENCE_END or self._recorded >= MAX_SPEECH:
            self._end()

    def _begin(self, preroll=()):
        self._recording = True
        self._chunks = list(preroll)
        self._recorded = 0.0
        self._quiet = 0.0
        self._set_state("recording")

    def _end(self):
        self._recording = False
        chunks, self._chunks = self._chunks, []
        if self.mode == "push":
            self._close()         # soltaste: el micrófono se cierra hasta la próxima vez
        speech = self._recorded - self._quiet
        if not chunks or speech < MIN_SPEECH:
            self._set_state("ready" if self._armed else "off")
            return
        import numpy as np   # recién acá: sin audio que pasar a texto no hace falta
        audio = np.concatenate(chunks)
        self._busy = True
        self._set_state("transcribing")
        threading.Thread(target=self._transcribe, args=(audio,), daemon=True).start()

    def _transcribe(self, audio):
        try:
            model = clip_subs.whisper_model(self.settings.get("model", "small"))
            segments, _info = model.transcribe(audio, language=self.settings.get("language") or None,
                                               vad_filter=True, beam_size=3, condition_on_previous_text=False)
            text = " ".join(s.text.strip() for s in segments).strip()
            self._transcribed.emit(text, "")
        except Exception as e:  # noqa: BLE001 - el error se muestra en la interfaz
            self._transcribed.emit("", str(e) or e.__class__.__name__)

    def _on_transcribed(self, text, error):
        self._busy = False
        self._set_state("ready" if self._armed else "off")
        if error:
            self.log.emit(f"× Whisper: {error}")
        elif text:
            self.heard.emit(text)

    def _set_state(self, state):
        if state != self.state:
            self.state = state
            self.state_changed.emit(state)

    def set_muted(self, muted):
        self.muted = bool(muted) and bool(self.settings.get("mute_while_speaking", True))

    def warm_up(self):
        """Carga el modelo de Whisper en segundo plano (la primera vez lo baja)."""
        if clip_subs.available():
            threading.Thread(target=self._load_model, daemon=True).start()

    def _load_model(self):
        try:
            clip_subs.whisper_model(self.settings.get("model", "small"))
        except Exception as e:  # noqa: BLE001
            self._transcribed.emit("", f"no se pudo cargar el modelo ({e})")
