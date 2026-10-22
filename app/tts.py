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
import unicodedata
from datetime import datetime

from PySide6.QtCore import QObject, QProcess, QTimer, Signal

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
WORKER_SCRIPT = os.path.join(BASE_DIR, "tts_worker.ps1")
POWERSHELL_64 = "powershell"
POWERSHELL_32 = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"),
                             "SysWOW64", "WindowsPowerShell", "v1.0", "powershell.exe")

VENDOR_WORDS = {"microsoft", "loquendo", "ivona", "scansoft", "cereproc", "acapela", "nuance"}
MOD_BADGE_KEYWORDS = ("moderator", "mod", "broadcaster", "owner", "streamer")
VIP_BADGE_KEYWORDS = ("vip",)
SUB_BADGE_KEYWORDS = ("sub", "subscriber", "founder", "sponsor", "member")
PRIVILEGED_BADGE_KEYWORDS = ("broadcaster", "moderator", "mod", "vip", "owner", "streamer")

URL_RE = re.compile(r"(https?://\S+|www\.\S+)", re.IGNORECASE)
KICK_EMOTE_RE = re.compile(r"\[emote:\d+:[^\]]*\]")
REPEAT_RE = re.compile(r"(.)\1{3,}")
SPACES_RE = re.compile(r"\s+")
JOB_TIMEOUT = 30          # segundos de más que puede tardar un mensaje antes de darlo por trabado
CHARS_PER_SECOND = 8      # para estimar cuánto puede tardar en leerse (bien lento, para no cortar a nadie)


from tts_neural import PREFIX as NEURAL_PREFIX, NeuralWorker  # noqa: E402
from tts_online import PREFIX as ONLINE_PREFIX, OnlineWorker  # noqa: E402


def default_command_for(voice_name):
    """'Microsoft Helena Desktop - Spanish (Spain)' -> '!helena'."""
    for prefix in (NEURAL_PREFIX, ONLINE_PREFIX):
        if voice_name.startswith(prefix):
            voice_name = voice_name[len(prefix):]
    words = [w for w in re.split(r"[\s\-_]+", voice_name) if w and w.lower() not in VENDOR_WORDS]
    first = unicodedata.normalize("NFKD", (words[0] if words else voice_name).lower())     # "tomás" -> "tomas"
    first = re.sub(r"[^a-z0-9]", "", first)
    return f"!{first or 'voz'}"


def short_voice_name(voice_name):
    if voice_name.startswith(NEURAL_PREFIX):       # "Neural · Daniela (Argentina)" -> "Daniela (neuronal)"
        return voice_name[len(NEURAL_PREFIX):].split(" (")[0] + " (neuronal)"
    if voice_name.startswith(ONLINE_PREFIX):       # "En línea · Tomás (Argentina)" -> "Tomás (en línea)"
        return voice_name[len(ONLINE_PREFIX):].split(" (")[0] + " (en línea)"
    words = [w for w in voice_name.split() if w.lower() not in VENDOR_WORDS]
    return words[0] if words else voice_name


def _badge_strings(badge):
    if isinstance(badge, dict):
        return [
            str(badge.get("type", "")).lower(),
            str(badge.get("badge_type", "")).lower(),
            str(badge.get("name", "")).lower(),
            str(badge.get("text", "")).lower(),
        ]
    return [str(badge).lower()]


def is_mod(badges):
    for badge in badges or []:
        for s in _badge_strings(badge):
            if any(k in s for k in MOD_BADGE_KEYWORDS):
                return True
    return False


def is_vip(badges):
    for badge in badges or []:
        for s in _badge_strings(badge):
            if any(k in s for k in VIP_BADGE_KEYWORDS):
                return True
    return False


def is_sub(badges):
    for badge in badges or []:
        for s in _badge_strings(badge):
            if any(k in s for k in SUB_BADGE_KEYWORDS):
                return True
    return False


def is_privileged(badges):
    """Broadcaster, owner, mod o VIP (saltean cooldown)."""
    for badge in badges or []:
        for s in _badge_strings(badge):
            if any(k in s for k in PRIVILEGED_BADGE_KEYWORDS):
                return True
    return False


def has_permission(permission_setting, badges):
    perm = (permission_setting or "all").strip().lower()
    if perm in ("all", "todos"):
        return True
    if perm in ("mods", "solo mods"):
        return is_mod(badges)
    if perm in ("subs", "subs_vips_mods", "solo subs+vips+mods", "sub_vip_mod"):
        return is_privileged(badges) or is_sub(badges)
    return True


MAX_CRASHES = 5   # caídas seguidas del worker antes de dejar de reintentar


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
        self._crashes = 0          # caídas seguidas sin llegar a READY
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
        # Bypass solo para este proceso y este script de la app: con RemoteSigned, Windows bloquea el
        # .ps1 si la app vino en un .zip bajado de internet (queda marcado como «de internet»)
        self.process.start(exe, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                                 "-File", WORKER_SCRIPT])

    def speak(self, voice, text, volume=100, rate=0, output="", file=""):
        """`file`: ruta de un .wav para grabar la voz en vez de reproducirla (Personajes IA)."""
        job = {"voice": voice, "text": text, "volume": int(volume), "rate": int(rate), "output": output}
        if file:
            job["file"] = file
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
                self._crashes = 0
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
            if was_busy:
                self.finished_job.emit(False, "worker caído")
            self._crashes += 1
            if self._crashes > MAX_CRASHES:
                # Se cae apenas arranca: reintentar para siempre solo llena el registro
                self.crashed.emit(f"El worker de TTS ({self.arch} bits) se cayó {MAX_CRASHES} veces seguidas: "
                                  "se dejó de reintentar. Reiniciá la app para probar de nuevo.")
                return
            self.crashed.emit(f"El worker de TTS ({self.arch} bits) se cerró inesperadamente.")
            QTimer.singleShot(2000 * self._crashes, self.start)   # cada vez espera un poco más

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
    settings_updated = Signal()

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
        self._started = 0.0   # cuándo empezó a leerse el mensaje actual
        # Si un worker se traba (SAPI colgado, red que no contesta) la cola no puede quedar parada
        self._watchdog = QTimer(self)
        self._watchdog.setInterval(2000)
        self._watchdog.timeout.connect(self._check_stuck)

        self.workers = {}
        for arch in ("64", "32"):
            if arch == "32" and not os.path.exists(POWERSHELL_32):
                continue
            worker = SapiWorker(arch, self)
            worker.voices_listed.connect(self._on_voices_listed)
            worker.ready.connect(self._pump)
            worker.finished_job.connect(self._on_job_finished)
            worker.crashed.connect(lambda msg: self._log(f"△ {msg}"))
            self.workers[arch] = worker
        # Las voces neuronales (Piper) son un worker más: el resto del motor no las distingue
        neural = NeuralWorker(self)
        neural.voices_listed.connect(self._on_voices_listed)
        neural.ready.connect(self._pump)
        neural.finished_job.connect(self._on_job_finished)
        self.workers["neural"] = neural
        # Y las voces en línea (Streamlabs, Microsoft), otro
        online = OnlineWorker(self.settings, self)
        online.voices_listed.connect(self._on_voices_listed)
        online.ready.connect(self._pump)
        online.finished_job.connect(self._on_job_finished)
        self.workers["online"] = online

    def forget_voice(self, name):
        """Una voz dejó de existir (se borró una neuronal): sale de las listas."""
        if self.voices.pop(name, None) is None:
            return
        if self.settings.get("default_voice") == name:
            self.settings["default_voice"] = next(iter(self.voices), "")
        self.voices_changed.emit(self.voice_list())
        self.settings_updated.emit()

    def start(self):
        for worker in self.workers.values():
            worker.start()
        self._watchdog.start()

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
        if arch == "64" or (arch not in ("neural", "online") and not self.outputs):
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

    def is_user_blocked(self, username):
        if not username:
            return False
        blocked = {u.strip().lower() for u in self.settings.get("blocked_users", []) if u.strip()}
        return username.strip().lower() in blocked

    # --- Entrada desde el chat ---
    def handle_chat(self, data):
        cfg = self.settings
        if not cfg.get("enabled", True):
            return
        platform = data.get("platform", "")
        username = data.get("username", "alguien")
        message = (data.get("message") or "").strip()
        badges = data.get("badges") or []

        # 1. Lista negra de usuarios
        if self.is_user_blocked(username):
            self._log(f"× Ignorado mensaje de @{username} (usuario bloqueado)")
            return

        # 2. Canjes de puntos de Kick con el título configurado
        if data.get("type") == "reward":
            reward = cfg.get("kick_reward", "").strip().lower()
            if reward and data.get("rewardTitle", "").strip().lower() == reward:
                text = data.get("userInput") or ""
                self._enqueue(username, platform, text, cfg.get("default_voice", ""), source="canje")
            return

        if not cfg.get("platforms", {}).get(platform, True):
            return

        # 3. Comandos de moderación por chat (solo mods / streamer)
        if self._handle_mod_command(message, username, badges):
            return

        # 4. Comando de voz personalizada (!voz)
        if self._handle_user_voice_command(message, username, platform, badges):
            return

        # 5. Matching de comando para hablar
        voice, text = self._match_command(message, username, platform)
        if voice is None:
            return

        # 6. Permisos por rol
        if not has_permission(cfg.get("permission", "all"), badges):
            self._log(f"× @{username} no tiene permiso para usar el TTS")
            return

        # 7. Cooldown (privilegiados saltean)
        privileged = is_privileged(badges)
        key = (platform, username.lower())
        now = time.monotonic()
        cooldown_time = int(cfg.get("cooldown", 0))
        wait = cooldown_time - (now - self._last_use.get(key, -1e9))
        if wait > 0 and not privileged:
            self._log(f"△ @{username} en cooldown ({int(wait)}s restantes)")
            return
        if self._enqueue(username, platform, text, voice):
            self._last_use[key] = now

    def _handle_mod_command(self, message, username, badges):
        prefix = (self.settings.get("mod_prefix") or "!tts").strip().lower()
        msg_lower = message.strip().lower()

        cmd_skip = f"{prefix}skip"
        cmd_clear = f"{prefix}clear"
        cmd_pause = f"{prefix}pause"
        cmd_resume = f"{prefix}resume"

        matched_action = None
        if msg_lower == cmd_skip or msg_lower.startswith(f"{cmd_skip} "):
            matched_action = "skip"
        elif msg_lower == cmd_clear or msg_lower.startswith(f"{cmd_clear} "):
            matched_action = "clear"
        elif msg_lower == cmd_pause or msg_lower.startswith(f"{cmd_pause} "):
            matched_action = "pause"
        elif msg_lower == cmd_resume or msg_lower.startswith(f"{cmd_resume} "):
            matched_action = "resume"

        if not matched_action:
            return False

        if not is_mod(badges):
            self._log(f"× @{username} intentó usar comando de moderación sin permisos")
            return True

        if matched_action == "skip":
            self.skip()
            self._log(f"○ @{username} omitió el mensaje actual vía chat")
        elif matched_action == "clear":
            self.clear()
            self._log(f"○ @{username} vació la cola vía chat")
        elif matched_action == "pause":
            self.set_paused(True)
            self._log(f"○ @{username} pausó el TTS vía chat")
        elif matched_action == "resume":
            self.set_paused(False)
            self._log(f"○ @{username} reanudó el TTS vía chat")

        return True

    def _handle_user_voice_command(self, message, username, platform, badges):
        msg_lower = message.strip().lower()
        if msg_lower != "!voz" and not msg_lower.startswith("!voz "):
            return False

        if not has_permission(self.settings.get("permission", "all"), badges):
            self._log(f"× @{username} no tiene permiso para usar el TTS")
            return True

        enabled_voices = [
            name for name in self.voices
            if self.settings.get("voices", {}).get(name, {}).get("enabled", True)
        ]
        enabled_voices.sort(key=lambda n: short_voice_name(n).lower())

        arg = message.strip()[4:].strip()

        # "!voz" sin argumentos -> listar voces con número
        if not arg:
            if not enabled_voices:
                self._log(f"○ @{username}: no hay voces habilitadas")
            else:
                lista = ", ".join(f"{i+1}. {short_voice_name(n)}" for i, n in enumerate(enabled_voices))
                self._log(f"○ @{username} voces disponibles: {lista}")
            return True

        # "!voz reset" -> restablecer preferencia
        if arg.lower() == "reset":
            key = f"{platform.lower()}:{username.lower()}"
            user_voices = self.settings.setdefault("user_voices", {})
            if key in user_voices:
                del user_voices[key]
                self.settings_updated.emit()
                self._log(f"○ @{username} restableció su voz a la predeterminada")
            else:
                self._log(f"※ @{username} no tenía voz preferida configurada")
            return True

        # "!voz <n|nombre parcial>"
        selected = None
        if arg.isdigit():
            idx = int(arg) - 1
            if 0 <= idx < len(enabled_voices):
                selected = enabled_voices[idx]
        else:
            arg_lower = arg.lower()
            for v in enabled_voices:
                if arg_lower == short_voice_name(v).lower() or arg_lower == v.lower():
                    selected = v
                    break
            if not selected:
                for v in enabled_voices:
                    if arg_lower in short_voice_name(v).lower() or arg_lower in v.lower():
                        selected = v
                        break

        if selected:
            key = f"{platform.lower()}:{username.lower()}"
            self.settings.setdefault("user_voices", {})[key] = selected
            self.settings_updated.emit()
            self._log(f"○ @{username} fijó su voz preferida a {short_voice_name(selected)}")
        else:
            self._log(f"△ @{username}: voz '{arg}' no encontrada o deshabilitada")

        return True

    def _match_command(self, message, username="", platform=""):
        lower = message.lower()
        for name, vcfg in self.settings.get("voices", {}).items():
            cmd = vcfg.get("command", "").strip().lower()
            if vcfg.get("enabled") and name in self.voices and cmd and \
                    (lower == cmd or lower.startswith(cmd + " ")):
                return name, message[len(cmd):].strip()
        cmd = self.settings.get("default_command", "!tts").strip().lower()
        if cmd and (lower == cmd or lower.startswith(cmd + " ")):
            text = message[len(cmd):].strip()
            if username and platform:
                key = f"{platform.lower()}:{username.lower()}"
                user_v = self.settings.get("user_voices", {}).get(key)
                if user_v and user_v in self.voices and \
                        self.settings.get("voices", {}).get(user_v, {}).get("enabled", True):
                    return user_v, text
            return self.settings.get("default_voice", ""), text
        return None, None

    def clean_text(self, text):
        """Devuelve (texto limpio, motivo de rechazo o None)."""
        text = KICK_EMOTE_RE.sub(" ", text)
        text = URL_RE.sub(" link ", text)
        text = REPEAT_RE.sub(r"\1\1\1", text)

        # Diccionario de pronunciación (palabra completa)
        replacements = self.settings.get("replacements", {})
        if isinstance(replacements, dict):
            for orig, repl in replacements.items():
                orig_clean = orig.strip()
                if orig_clean:
                    text = re.sub(rf"\b{re.escape(orig_clean)}\b", repl, text, flags=re.IGNORECASE)

        text = SPACES_RE.sub(" ", text).strip()
        lower = text.lower()
        for word in self.settings.get("banned_words", []):
            word = word.strip().lower()
            if word and re.search(rf"\b{re.escape(word)}\b", lower):
                return None, "palabra prohibida"
        if not text:
            return None, "mensaje vacío"
        max_len = int(self.settings.get("max_length", 200))
        if max_len > 0 and len(text) > max_len:
            text = text[:max_len].rsplit(" ", 1)[0] or text[:max_len]
        return text, None

    def _enqueue(self, username, platform, text, voice, source="chat"):
        text, reason = self.clean_text(text)
        if text is None:
            self._log(f"○ Filtrado mensaje de @{username} ({reason})")
            return False
        if len(self.queue) >= int(self.settings.get("max_queue", 20)):
            self._log(f"× Cola llena, descartado mensaje de @{username}")
            return False

        # Límite por usuario en cola
        max_user = int(self.settings.get("max_per_user", 2))
        if max_user > 0 and username:
            user_count = sum(1 for item in self.queue if (item.get("user") or "").lower() == username.lower())
            if user_count >= max_user:
                self._log(f"× Límite de mensajes en cola alcanzado para @{username} ({user_count}/{max_user})")
                return False

        if voice not in self.voices:
            voice = self.settings.get("default_voice", "")
        self.queue.append({"user": username, "platform": platform, "text": text,
                           "voice": voice, "source": source})
        self._log(f"○ @{username} ({source}, {short_voice_name(voice)}): {text}")
        self._emit_queue()
        self._pump()
        return True

    def handle_alert(self, data):
        cfg = self.settings
        if not cfg.get("enabled", True) or not cfg.get("read_alerts", False):
            return

        platform = (data.get("platform") or "").lower()
        if platform and not cfg.get("platforms", {}).get(platform, True):
            return

        username = (data.get("username") or "Alguien").strip()
        if self.is_user_blocked(username):
            return

        event_type = (data.get("type") or "other").strip().lower()
        amount = data.get("amountText") or data.get("amount", 1)
        title = (data.get("title") or "").strip()
        message = (data.get("message") or "").strip()

        templates = cfg.get("alert_templates", {})
        tmpl = templates.get(event_type) or templates.get("other") or "{user} envió una alerta en {platform}"

        plat_display = platform.capitalize() if platform else ""
        try:
            text = tmpl.format(
                user=username,
                amount=amount,
                platform=plat_display,
                title=title,
                message=message,
            ).strip()
        except Exception:
            text = f"{username} envió una alerta en {plat_display}"

        voice = cfg.get("default_voice", "")
        self._enqueue(username, platform, text, voice, source="alerta")

    def speak_test(self, voice, text):
        """Prueba desde el dashboard: va primera en la cola y sin filtros de chat."""
        self.queue.insert(0, {"user": "", "platform": "", "text": text, "voice": voice, "source": "prueba"})
        self._emit_queue()
        self._pump()

    # --- Control de la cola ---
    def _worker_for(self, voice):
        # Una voz en línea se puede probar antes de agregarla: todavía no está en la lista
        fallback = "online" if voice.startswith(ONLINE_PREFIX) else "64"
        return self.workers.get(self.voices.get(voice, fallback))

    def skip(self):
        if self.current:
            worker = self._worker_for(self.current["voice"])
            if worker:
                worker.skip()

    def job_limit(self, text):
        """Segundos que puede tardar un mensaje antes de darlo por trabado."""
        return JOB_TIMEOUT + len(text) / CHARS_PER_SECOND

    def _check_stuck(self):
        item = self.current
        if item and time.monotonic() - self._started > self.job_limit(item.get("spoken", item["text"])):
            self._log(f"△ La voz {short_voice_name(item['voice'])} se trabó: se omite el mensaje y se reinicia")
            worker = self._worker_for(item["voice"])
            if worker is not None and worker.busy:
                worker.skip()
            else:
                self._on_job_finished(False, "trabado")

    def remove(self, index):
        if 0 <= index < len(self.queue):
            item = self.queue.pop(index)
            self._log(f"○ Eliminado de la cola: @{item['user']}")
            self._emit_queue()

    def clear(self):
        self.queue.clear()
        self._emit_queue()

    def set_paused(self, paused):
        self.paused = paused
        self._log("○ TTS en pausa" if paused else "○ TTS reanudado")
        self._pump()

    def _pump(self):
        if self.paused or self.current or not self.queue:
            return
        item = self.queue[0]
        worker = self._worker_for(item["voice"])
        if worker is None or not worker.is_ready or worker.busy:
            return  # se reintenta cuando el worker avise "ready"
        self.queue.pop(0)
        self.current = item
        vcfg = self.settings.get("voices", {}).get(item["voice"], {})
        spoken = item["text"]
        if self.settings.get("read_username", True) and item["user"] and item.get("source") != "alerta":
            spoken = f"{item['user']} dice: {spoken}"
        item["spoken"] = spoken
        self._started = time.monotonic()
        worker.speak(item["voice"], spoken, vcfg.get("volume", 100), vcfg.get("rate", 0),
                     self.settings.get("output", ""))
        self.now_playing.emit(self._describe(item))
        self._emit_queue()

    def _on_job_finished(self, ok, error):
        item = self.current
        self.current = None
        self.now_playing.emit("")
        if item:
            if ok:
                self._log(f"○ Leído: @{item['user'] or 'prueba'}")
            elif error == "omitido":
                self._log(f"○ Omitido: @{item['user'] or 'prueba'}")
            else:
                self._log(f"× Error leyendo mensaje de @{item['user'] or 'prueba'}: {error}")
        self._pump()

    def _describe(self, item):
        plat = f"[{item['platform'].upper()}] " if item["platform"] else ""
        user = f"@{item['user']}" if item["user"] else "(prueba)"
        return f"{plat}{user} ({short_voice_name(item['voice'])}): {item['text']}"

    def _emit_queue(self):
        self.queue_changed.emit([self._describe(i) for i in self.queue])

    def _log(self, msg):
        self.log.emit(f"[{datetime.now():%H:%M:%S}] {msg}")
