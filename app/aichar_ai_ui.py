"""Personajes IA → IA y chat: servicio, reglas, chat y micrófono."""
from __future__ import annotations

import sys
import threading

from PySide6.QtCore import QProcess, QTimer
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QDoubleSpinBox,
    QLineEdit,
    QPlainTextEdit,
    QWidget,
)

import aichar
import aichar_llm
import aichar_mic
import clip_subs
import ui_kit as ui
from aichar_common_ui import (  # noqa: F401
    PLATFORMS,
    PERMISSIONS,
    MIC_MODES,
    WHISPER_MODELS,
    LANGUAGES,
    POSITIONS,
    PHASES,
    MIC_STATES,
    narrow,
    swap,
    LevelMeter,
)


class AiCharAiMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # IA y chat
    # ------------------------------------------------------------------
    def create_ai_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()
        brain = self._ai_brain_panel(cfg)
        rules = self._ai_rules_panel(cfg)
        chat = self._ai_chat_panel(cfg)
        mic = self._ai_mic_panel(cfg)

        lay.addLayout(ui.columns([brain, rules], [chat, mic], stretches=[1, 1]))
        return body

    def _ai_brain_panel(self, cfg):
        brain = ui.Panel("Inteligencia artificial")
        form = ui.FormGrid()
        self.seg_provider = ui.Segmented(aichar_llm.PROVIDERS, cfg.get("provider", "gemini"))
        self.seg_provider.changed.connect(self._set_provider)
        form.add_row("Servicio", self.seg_provider)
        gemini = self._provider_form("gemini", aichar_llm.GEMINI_MODELS, "aistudio.google.com/apikey")
        openai = self._provider_form("openai", aichar_llm.OPENAI_MODELS, "platform.openai.com/api-keys")
        form.add_full(gemini)
        form.add_full(openai)
        self.show_provider = swap(gemini, openai)
        self.show_provider(1 if cfg.get("provider") == "openai" else 0)
        temp = QDoubleSpinBox()
        temp.setRange(0.0, 2.0)
        temp.setSingleStep(0.1)
        temp.setValue(float(cfg.get("temperature", 1.0)))
        temp.valueChanged.connect(lambda v: (cfg.__setitem__("temperature", round(v, 2)), self._save()))
        form.add_row("Creatividad", temp, hint="0 = siempre lo mismo, 1 = normal, más de 1 = delirante.")
        form.add_row("Largo", self._spin(cfg, "max_sentences", 1, 6, " oraciones", default=2))
        form.add_row("Tope", self._spin(cfg, "max_chars", 60, 1000, " letras", default=300),
                     hint="Si la IA se va de largo, se corta acá.")
        form.add_row("Memoria", self._spin(cfg, "history", 0, 30, " intercambios", "Sin memoria", default=8))
        form.add_row("Tope por hora", self._spin(cfg, "max_per_hour", 0, 2000, " pedidos", "Sin tope", default=60),
                     hint="Cada respuesta es un pedido que se cobra. Al llegar al tope, no contesta hasta "
                          "que pase la hora.")
        self.lbl_usage = ui.status_text()
        form.add_row("Pedidos", self.lbl_usage)
        form.add_full(self._check("Moderar lo que dicen antes de que salga al aire", cfg, "moderation"))
        brain.add(form)
        self.lbl_test = ui.status_text()
        self.btn_test = ui.button("Probar conexión", "primary", on_click=self._test_ai)
        brain.add(ui.button_row(self.btn_test))
        brain.add(self.lbl_test)
        brain.add(ui.note("La clave se guarda cifrada con tu usuario de Windows y no va en la copia de "
                          "seguridad: al restaurarla en otra PC hay que pegarla de nuevo."))
        brain.add(ui.note("Privacidad: los mensajes del chat (con los nombres de quien escribe), los de las "
                          "donaciones y lo que digas por micrófono (ya pasado a texto en tu PC) se mandan a "
                          "Google u OpenAI para que el personaje conteste. Con una clave gratis de Gemini, "
                          "Google puede usarlos para mejorar sus productos: para un canal con público, "
                          "conviene una clave paga y avisarlo en el panel del canal."))
        brain.add(ui.note("La moderación usa los filtros de seguridad de Gemini o la API de moderación de "
                          "OpenAI. Con un servicio compatible que no tenga moderación, apagala: si no, el "
                          "personaje no dice nada."))
        self._usage_timer = QTimer(self)
        self._usage_timer.timeout.connect(self._show_usage)
        self._usage_timer.start(5000)
        self._show_usage()
        return brain

    def _ai_rules_panel(self, cfg):
        rules = ui.Panel("Reglas para todos")
        form = ui.FormGrid()
        form.add_row("Tu nombre", self._line(cfg, "streamer_name", "vacío = el perfil de Kick"),
                     hint="Así te llaman los personajes.")
        rules.add(form)
        txt = QPlainTextEdit(cfg.get("rules", ""))
        txt.setMinimumHeight(110)
        txt.textChanged.connect(lambda: (cfg.__setitem__("rules", txt.toPlainText()), self._save()))
        rules.add(txt)
        rules.add(self._check("Mostrar lo que dicen en un globo", cfg, "subtitles", resend=True))
        rules.add(self._check("Mostrar a los personajes solo mientras hablan", cfg, "only_talking",
                              resend=True))
        form = ui.FormGrid()
        self.cmb_output = narrow(QComboBox())
        self._fill_outputs()
        self.cmb_output.currentIndexChanged.connect(self._set_output)
        form.add_row("Salida del audio", ui.inline(self.cmb_output, ui.button("Actualizar", "ghost", "small",
                                                                              on_click=self._fill_outputs),
                                                   spacing=6, stretch_end=False),
                     hint="Con una salida de Windows la voz suena desde la app y el overlay solo mueve la boca.")
        form.add_row("Palabras prohibidas", self._line(cfg, "banned_words", "palabras separadas por coma",
                                                       as_list=True),
                     hint="Si la respuesta tiene una, aunque venga con espacios, puntos o números en vez de "
                          "letras, el personaje no dice nada.")
        rules.add(form)
        rules.add(ui.note("Se suman a la personalidad de cada personaje. También cuentan las palabras "
                          "prohibidas del Texto a voz."))
        return rules

    def _ai_chat_panel(self, cfg):
        chat = ui.Panel("Chat")
        c = cfg["chat"]
        form = ui.FormGrid()
        form.add_row("Comando general", self._line(c, "command", "!ia"),
                     hint="Le habla al personaje principal. Cada personaje tiene además su comando.")
        form.add_full(self._check("Contestar cuando nombran a un personaje", c, "mentions"))
        form.add_full(self._check("Escuchar el chat y comentarlo", c, "listen", default=False))
        form.add_row("Escuchar cada", self._spin(c, "listen_seconds", 10, 600, " s", default=30),
                     hint="Junta lo que se escribió en ese rato y el personaje principal lo comenta.")
        form.add_full(self._check("Contestar mensajes del chat al azar", c, "random", default=False))
        form.add_row("Al azar cada", self._spin(c, "random_seconds", 15, 900, " s", default=90),
                     hint="Si también escucha el chat, esto no se usa.")
        form.add_full(self._check("Comentar subs, regalos, donaciones y raids", c, "alerts", default=False))
        form.add_row("Quién puede", self._combo(PERMISSIONS, c.get("permission", "all"),
                                                lambda v: (c.__setitem__("permission", v), self._save())))
        form.add_row("Cooldown", self._spin(c, "cooldown", 0, 600, " s por usuario", "Sin cooldown", default=30))
        form.add_row("Cola", self._spin(c, "max_queue", 1, 20, " mensajes", default=4))
        form.add_row("Descartar", self._spin(c, "max_wait", 0, 600, " s esperando", "Nunca", default=60),
                     hint="Un mensaje viejo ya no tiene sentido contestarlo.")
        platforms = c.setdefault("platforms", {})
        form.add_row("Plataformas", ui.inline(*[self._check(name, platforms, key) for key, name in PLATFORMS],
                                              spacing=14))
        form.add_row("Bloqueados", self._line(c, "blocked_users", "usuarios separados por coma", as_list=True))
        form.add_row("Bots", self._line(c, "ignore", "usuarios separados por coma", as_list=True))
        chat.add(form)
        chat.add(ui.note("Mods, VIPs y el streamer no tienen cooldown. El micrófono y lo que escribís en el "
                          "Panel pasan antes que el chat."))
        return chat

    def _ai_mic_panel(self, cfg):
        mic = ui.Panel("Micrófono")
        m = cfg["mic"]
        form = ui.FormGrid()
        self.cmb_device = narrow(QComboBox())
        self._fill_devices()
        self.cmb_device.currentIndexChanged.connect(self._set_device)
        form.add_row("Micrófono", ui.inline(self.cmb_device, ui.button("Actualizar", "ghost", "small",
                                                                        on_click=self._fill_devices),
                                            spacing=6, stretch_end=False))
        form.add_row("Reconocimiento", self._combo(WHISPER_MODELS, m.get("model", "small"), self._set_model))
        form.add_row("Idioma", self._combo(LANGUAGES, m.get("language", "es"),
                                           lambda v: (m.__setitem__("language", v), self._save())))
        form.add_row("Sensibilidad", self._spin(m, "threshold", 1, 20, default=4),
                     hint="Siempre escuchando: más bajo = te escucha aunque hables bajito (y también el ruido).")
        form.add_full(self._check("Siempre escuchando: solo si nombrás a un personaje", m, "need_name"))
        form.add_full(self._check("No escuchar mientras habla un personaje", m, "mute_while_speaking"))
        mic.add(form)
        self.lbl_whisper = ui.status_text()
        self.btn_whisper = ui.button("Instalar reconocimiento de voz", on_click=self._install_whisper)
        mic.add(ui.button_row(self.btn_whisper))
        mic.add(self.lbl_whisper)
        mic.add(ui.note("Se usa faster-whisper en tu compu (sin internet ni costo); es el mismo que los "
                        "subtítulos del Clipper. La primera vez baja el modelo."))
        self._sync_whisper()
        return mic

    def _provider_form(self, provider, models, key_url):
        cfg = self.cfg
        w = QWidget()
        form = ui.FormGrid()
        w.setLayout(form)
        key = self._line(cfg, f"{provider}_key", "pegá tu clave", password=True)
        show = QCheckBox("Mostrar")
        show.toggled.connect(lambda v: key.setEchoMode(QLineEdit.Normal if v else QLineEdit.Password))
        form.add_row("Clave (API key)", ui.inline(key, show, spacing=8, stretch_end=False),
                     hint=f"La sacás de {key_url}")
        cmb = QComboBox()
        cmb.setEditable(True)
        cmb.addItems(models)
        current = aichar_llm.gemini_model(cfg) if provider == "gemini" else cfg.get(f"{provider}_model")
        cmb.setCurrentText(current or models[0])

        def set_model():
            cfg[f"{provider}_model"] = cmb.currentText().strip() or models[0]
            self._save()
        cmb.currentTextChanged.connect(lambda _: set_model())
        form.add_row("Modelo", cmb, hint="Podés escribir otro nombre de modelo si sale uno nuevo.")
        if provider == "openai":
            form.add_row("Dirección", self._line(cfg, "openai_base", "vacío = api.openai.com"),
                         hint="Solo para servicios compatibles con OpenAI (por ejemplo, OpenRouter).")
        return w

    def _set_provider(self, provider):
        self.cfg["provider"] = provider
        self.show_provider(1 if provider == "openai" else 0)
        self._save()

    def _test_ai(self):
        self.btn_test.setEnabled(False)
        ui.set_status_text(self.lbl_test, "idle", "Preguntando…")
        cfg = dict(self.cfg)

        def run():
            try:
                reply = aichar_llm.complete(cfg, "Contestá con una sola palabra.",
                                            [{"role": "user", "text": "Decí «hola»."}])
                self._test_done.emit(True, reply)
            except Exception as e:  # noqa: BLE001
                self._test_done.emit(False, str(e))
        threading.Thread(target=run, daemon=True).start()

    def _on_test_done(self, ok, text):
        self.btn_test.setEnabled(True)
        if ok:
            ui.set_status_text(self.lbl_test, "ok", f"Funciona. Respondió: {text[:80]}")
        else:
            ui.set_status_text(self.lbl_test, "error", f"No funcionó: {text}")

    def _fill_outputs(self):
        current = self.cfg.get("output", "")
        self.cmb_output.blockSignals(True)
        self.cmb_output.clear()
        self.cmb_output.addItem("El overlay de OBS (fuente de navegador)", "")
        for name in aichar.VoicePlayer.devices():
            self.cmb_output.addItem(name, name)
        idx = self.cmb_output.findData(current)
        if idx < 0 and current:
            self.cmb_output.addItem(f"{current} (no conectada)", current)
            idx = self.cmb_output.count() - 1
        self.cmb_output.setCurrentIndex(max(0, idx))
        self.cmb_output.blockSignals(False)

    def _set_output(self, _):
        self.cfg["output"] = self.cmb_output.currentData() or ""
        self._save()

    def _fill_devices(self):
        m = self.cfg["mic"]
        self.cmb_device.blockSignals(True)
        self.cmb_device.clear()
        self.cmb_device.addItem("El predeterminado de Windows", "")
        for name in aichar_mic.input_devices():
            self.cmb_device.addItem(name, name)
        idx = self.cmb_device.findData(m.get("device", ""))
        if idx < 0 and m.get("device"):
            self.cmb_device.addItem(f"{m['device']} (no conectado)", m["device"])
            idx = self.cmb_device.count() - 1
        self.cmb_device.setCurrentIndex(max(0, idx))
        self.cmb_device.blockSignals(False)

    def _set_device(self, _):
        self.cfg["mic"]["device"] = self.cmb_device.currentData() or ""
        self._save()
        if self.mic.mode != "off":
            self.restart_mic()

    def _set_model(self, model):
        self.cfg["mic"]["model"] = model
        self._save()
        if self.mic.mode != "off":
            self.mic.warm_up()

    def _sync_whisper(self):
        if not hasattr(self, "btn_whisper"):
            return
        ok = clip_subs.available()
        self.btn_whisper.setVisible(not ok)
        if ok:
            ui.set_status_text(self.lbl_whisper, "ok", "Reconocimiento de voz instalado.")
        else:
            ui.set_status_text(self.lbl_whisper, "warn", "Para el micrófono falta instalar faster-whisper (una vez).")

    def _install_whisper(self):
        self.btn_whisper.setEnabled(False)
        ui.set_status_text(self.lbl_whisper, "idle", "Instalando faster-whisper… (puede tardar unos minutos)")
        proc = QProcess(self)
        self._pip = proc
        proc.setProgram(sys.executable.replace("pythonw.exe", "python.exe"))
        proc.setArguments(["-m", "pip", "install", "--user", "faster-whisper"])

        def finished(code, _status):
            self.btn_whisper.setEnabled(True)
            if code == 0:
                import importlib
                importlib.invalidate_caches()
                self._sync_whisper()
                if self.mic.mode != "off":
                    self.restart_mic()
            else:
                err = bytes(proc.readAllStandardError()).decode("utf-8", "replace").strip().splitlines()
                ui.set_status_text(self.lbl_whisper, "error", "No se pudo instalar: " + (err[-1] if err else str(code)))
        proc.finished.connect(finished)
        proc.start()
