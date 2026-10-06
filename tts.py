"""Motor de Text-to-Speech de Streamer Hub (voces SAPI de Windows).

La síntesis corre en procesos PowerShell persistentes (tts_worker.ps1): uno de 64 bits
y, solo si hay voces que únicamente existen en 32 bits (Loquendo, etc.), otro de 32.
Omitir un mensaje = matar el worker; se relanza solo.
"""
import base64
import json
import os
import re
import time
from datetime import datetime

from PySide6.QtCore import QObject, QProcess, QTimer, Signal

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
WORKER_SCRIPT = os.path.join(BASE_DIR, "tts_worker.ps1")
POWERSHELL_64 = "powershell"
POWERSHELL_32 = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"),
                             "SysWOW64", "WindowsPowerShell", "v1.0", "powershell.exe")

VENDOR_WORDS = {"microsoft", "loquendo", "ivona", "scansoft", "cereproc", "acapela", "nuance"}
PRIVILEGED_BADGES = ("broadcaster", "moderator", "vip", "owner")

URL_RE = re.compile(r"(https?://\S+|www\.\S+)", re.IGNORECASE)
KICK_EMOTE_RE = re.compile(r"\[emote:\d+:[^\]]*\]")
REPEAT_RE = re.compile(r"(.)\1{3,}")
SPACES_RE = re.compile(r"\s+")


def default_command_for(voice_name):
    """'Microsoft Helena Desktop - Spanish (Spain)' -> '!helena'."""
    words = [w for w in re.split(r"[\s\-_]+", voice_name) if w and w.lower() not in VENDOR_WORDS]
    first = re.sub(r"[^a-z0-9]", "", (words[0] if words else voice_name).lower())
    return f"!{first or 'voz'}"


def short_voice_name(voice_name):
    words = [w for w in voice_name.split() if w.lower() not in VENDOR_WORDS]
    return words[0] if words else voice_name


def is_privileged(badges):
    for badge in badges or []:
        badge_type = str(badge.get("type", "")).lower() if isinstance(badge, dict) else ""
        if any(p in badge_type for p in PRIVILEGED_BADGES):
            return True
    return False


class SapiWorker(QObject):
    """Un proceso tts_worker.ps1 de una arquitectura concreta (32 o 64 bits)."""
    voices_listed = Signal(str, list, list)  # arch, voces, salidas de audio
    ready = Signal()
    finished_job = Signal(bool, str)  # ok, mensaje de error
    crashed = Signal(str)

    def __init__(self, arch, parent=None):
        super().__init__(parent)
        self.arch = arch
        self.is_ready = False
        self.busy = False
        self._shutting_down = False
        self._skipping = False
        self._buffer = ""
        self._voices = []
        self._outputs = []

        self.process = QProcess(self)
        self.process.readyReadStandardOutput.connect(self._read_output)
        self.process.finished.connect(self._on_finished)
        self.process.errorOccurred.connect(self._on_error)

    def start(self):
        if self.process.state() != QProcess.NotRunning:
            return
        exe = POWERSHELL_64 if self.arch == "64" else POWERSHELL_32
        self.is_ready = False
        self.busy = False
        self._voices, self._outputs = [], []
        self.process.start(exe, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                                 "-File", WORKER_SCRIPT])

    def speak(self, voice, text, volume=100, rate=0, output=""):
        job = {"voice": voice, "text": text, "volume": int(volume), "rate": int(rate), "output": output}
        line = base64.b64encode(json.dumps(job).encode("utf-8")) + b"\n"
        self.busy = True
        self.process.write(line)

    def skip(self):
        """SAPI habla de forma bloqueante dentro del worker: cortar = matar y relanzar."""
        if self.process.state() != QProcess.NotRunning:
            self._skipping = True
            self.process.kill()

    def shutdown(self):
        self._shutting_down = True
        if self.process.state() != QProcess.NotRunning:
            self.process.kill()
            self.process.waitForFinished(1000)

    def _read_output(self):
        self._buffer += bytes(self.process.readAllStandardOutput()).decode("utf-8", errors="replace")
        *lines, self._buffer = self._buffer.split("\n")
        for line in lines:
            line = line.strip().lstrip("\ufeff")
            if line.startswith("VOICE|"):
                self._voices.append(line[6:])
            elif line.startswith("OUTPUT|"):
                self._outputs.append(line[7:])
            elif line == "READY":
                self.is_ready = True
                self.voices_listed.emit(self.arch, self._voices, self._outputs)
                self.ready.emit()
            elif line == "DONE":
                self.busy = False
                self.finished_job.emit(True, "")
            elif line.startswith("ERROR|"):
                self.busy = False
                self.finished_job.emit(False, line[6:])

    def _on_finished(self, *_):
        was_busy = self.busy
        self.is_ready = False
        self.busy = False
        if self._shutting_down:
            return
        if self._skipping:
            self._skipping = False
            if was_busy:
                self.finished_job.emit(False, "omitido")
            self.start()
        else:
            self.crashed.emit(f"El worker de TTS ({self.arch} bits) se cerró inesperadamente.")
            if was_busy:
                self.finished_job.emit(False, "worker caído")
            QTimer.singleShot(2000, self.start)

    def _on_error(self, error):
        if error == QProcess.FailedToStart:
            self._shutting_down = True  # no reintentar en bucle
            self.crashed.emit(f"No se pudo iniciar PowerShell de {self.arch} bits para el TTS.")


class TtsEngine(QObject):
    """Cola de mensajes, reglas (comandos, permisos, cooldown, filtros) y despacho a los workers."""
    voices_changed = Signal(list)    # [{"name", "arch"}]
    outputs_changed = Signal(list)   # [descripción]
    queue_changed = Signal(list)     # [texto para mostrar]
    now_playing = Signal(str)        # "" cuando no habla nadie
    log = Signal(str)

    def __init__(self, settings, parent=None):
        super().__init__(parent)
        self.settings = settings  # dict compartido con la UI (sección "tts" de hub_settings)
        self.queue = []
        self.current = None
        self.paused = False
        self.voices = {}     # nombre -> arch ("64" | "32")
        self.outputs = []
        self._last_use = {}  # (plataforma, usuario) -> time.monotonic()
        self._listed = set()  # arquitecturas que ya reportaron sus voces

        self.workers = {}
        for arch in ("64", "32"):
            if arch == "32" and not os.path.exists(POWERSHELL_32):
                continue
            worker = SapiWorker(arch, self)
            worker.voices_listed.connect(self._on_voices_listed)
            worker.ready.connect(self._pump)
            worker.finished_job.connect(self._on_job_finished)
            worker.crashed.connect(lambda msg: self._log(f"⚠️ {msg}"))
            self.workers[arch] = worker

    def start(self):
        for worker in self.workers.values():
            worker.start()

    def shutdown(self):
        for worker in self.workers.values():
            worker.shutdown()

    # --- Voces ---
    def _on_voices_listed(self, arch, voices, outputs):
        changed = False
        for name in voices:
            # Si una voz existe en ambas arquitecturas, preferimos 64 bits
            if name not in self.voices or (arch == "64" and self.voices[name] != "64"):
                self.voices[name] = arch
                changed = True
            if name not in self.settings["voices"]:
                self.settings["voices"][name] = {
                    "enabled": True, "command": default_command_for(name), "volume": 100, "rate": 0,
                }
        if arch == "64" or not self.outputs:
            self.outputs = outputs
            self.outputs_changed.emit(outputs)

        self._listed.add(arch)
        if "32" in self.workers and self._listed >= set(self.workers) \
                and not any(a == "32" for a in self.voices.values()):
            # No hay voces exclusivas de 32 bits: ese worker sobra
            worker = self.workers.pop("32")
            QTimer.singleShot(0, worker.shutdown)

        if not self.settings["default_voice"] and self.voices:
            self.settings["default_voice"] = next(iter(self.voices))
        if changed:
            self.voices_changed.emit(self.voice_list())

    def voice_list(self):
        return [{"name": n, "arch": a} for n, a in self.voices.items()]

    # --- Entrada desde el chat ---
    def handle_chat(self, data):
        cfg = self.settings
        if not cfg["enabled"]:
            return
        platform = data.get("platform", "")
        username = data.get("username", "alguien")
        message = (data.get("message") or "").strip()

        # Canjes de puntos de Kick con el título configurado
        if data.get("type") == "reward":
            reward = cfg["kick_reward"].strip().lower()
            if reward and data.get("rewardTitle", "").strip().lower() == reward:
                text = data.get("userInput") or ""
                self._enqueue(username, platform, text, cfg["default_voice"], source="canje")
            return

        if not cfg["platforms"].get(platform, True):
            return

        voice, text = self._match_command(message)
        if voice is None:
            return

        privileged = is_privileged(data.get("badges"))
        if cfg["permission"] == "mods" and not privileged:
            self._log(f"🚫 @{username} no tiene permiso para usar el TTS")
            return

        key = (platform, username.lower())
        now = time.monotonic()
        wait = cfg["cooldown"] - (now - self._last_use.get(key, -1e9))
        if wait > 0 and not privileged:
            self._log(f"⏱️ @{username} en cooldown ({int(wait)}s restantes)")
            return
        if self._enqueue(username, platform, text, voice):
            self._last_use[key] = now

    def _match_command(self, message):
        lower = message.lower()
        for name, vcfg in self.settings["voices"].items():
            cmd = vcfg.get("command", "").strip().lower()
            if vcfg.get("enabled") and name in self.voices and cmd and \
                    (lower == cmd or lower.startswith(cmd + " ")):
                return name, message[len(cmd):].strip()
        cmd = self.settings["default_command"].strip().lower()
        if cmd and (lower == cmd or lower.startswith(cmd + " ")):
            return self.settings["default_voice"], message[len(cmd):].strip()
        return None, None

    def clean_text(self, text):
        """Devuelve (texto limpio, motivo de rechazo o None)."""
        text = KICK_EMOTE_RE.sub(" ", text)
        text = URL_RE.sub(" link ", text)
        text = REPEAT_RE.sub(r"\1\1\1", text)
        text = SPACES_RE.sub(" ", text).strip()
        lower = text.lower()
        for word in self.settings["banned_words"]:
            word = word.strip().lower()
            if word and re.search(rf"\b{re.escape(word)}\b", lower):
                return None, "palabra prohibida"
        if not text:
            return None, "mensaje vacío"
        max_len = int(self.settings["max_length"])
        if max_len > 0 and len(text) > max_len:
            text = text[:max_len].rsplit(" ", 1)[0] or text[:max_len]
        return text, None

    def _enqueue(self, username, platform, text, voice, source="chat"):
        text, reason = self.clean_text(text)
        if text is None:
            self._log(f"🧹 Filtrado mensaje de @{username} ({reason})")
            return False
        if len(self.queue) >= int(self.settings["max_queue"]):
            self._log(f"📛 Cola llena, descartado mensaje de @{username}")
            return False
        if voice not in self.voices:
            voice = self.settings["default_voice"]
        self.queue.append({"user": username, "platform": platform, "text": text,
                           "voice": voice, "source": source})
        self._log(f"➕ @{username} ({source}, {short_voice_name(voice)}): {text}")
        self._emit_queue()
        self._pump()
        return True

    def speak_test(self, voice, text):
        """Prueba desde el dashboard: va primera en la cola y sin filtros de chat."""
        self.queue.insert(0, {"user": "", "platform": "", "text": text, "voice": voice, "source": "prueba"})
        self._emit_queue()
        self._pump()

    # --- Control de la cola ---
    def skip(self):
        if self.current:
            worker = self.workers.get(self.voices.get(self.current["voice"], "64"))
            if worker:
                worker.skip()

    def remove(self, index):
        if 0 <= index < len(self.queue):
            item = self.queue.pop(index)
            self._log(f"🗑️ Eliminado de la cola: @{item['user']}")
            self._emit_queue()

    def clear(self):
        self.queue.clear()
        self._emit_queue()

    def set_paused(self, paused):
        self.paused = paused
        self._log("⏸️ TTS en pausa" if paused else "▶️ TTS reanudado")
        self._pump()

    def _pump(self):
        if self.paused or self.current or not self.queue:
            return
        item = self.queue[0]
        worker = self.workers.get(self.voices.get(item["voice"], "64"))
        if worker is None or not worker.is_ready or worker.busy:
            return  # se reintenta cuando el worker avise "ready"
        self.queue.pop(0)
        self.current = item
        vcfg = self.settings["voices"].get(item["voice"], {})
        spoken = item["text"]
        if self.settings["read_username"] and item["user"]:
            spoken = f"{item['user']} dice: {spoken}"
        worker.speak(item["voice"], spoken, vcfg.get("volume", 100), vcfg.get("rate", 0),
                     self.settings["output"])
        self.now_playing.emit(self._describe(item))
        self._emit_queue()

    def _on_job_finished(self, ok, error):
        item = self.current
        self.current = None
        self.now_playing.emit("")
        if item:
            if ok:
                self._log(f"🔊 Leído: @{item['user'] or 'prueba'}")
            elif error == "omitido":
                self._log(f"⏭️ Omitido: @{item['user'] or 'prueba'}")
            else:
                self._log(f"❌ Error leyendo mensaje de @{item['user'] or 'prueba'}: {error}")
        self._pump()

    def _describe(self, item):
        plat = f"[{item['platform'].upper()}] " if item["platform"] else ""
        user = f"@{item['user']}" if item["user"] else "(prueba)"
        return f"{plat}{user} ({short_voice_name(item['voice'])}): {item['text']}"

    def _emit_queue(self):
        self.queue_changed.emit([self._describe(i) for i in self.queue])

    def _log(self, msg):
        self.log.emit(f"[{datetime.now():%H:%M:%S}] {msg}")
