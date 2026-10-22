"""Pestañas de Personajes IA: panel en vivo, editor de personajes e IA y chat, más la ayuda y la vista previa.

La lógica vive en aichar.py (motor), aichar_llm.py (Gemini / OpenAI) y aichar_mic.py (micrófono);
acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

import copy
import sys
import threading

from PySide6.QtCore import QObject, QProcess, QRectF, QSize, Qt, QTimer, Signal
from PySide6.QtGui import QPainter
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QDoubleSpinBox,
    QFileDialog,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMessageBox,
    QPlainTextEdit,
    QSizePolicy,
    QSpinBox,
    QWidget,
)

import aichar
import aichar_llm
import aichar_mic
import clip_subs
import ui_kit as ui
from hub_server import tool_url
from tts import short_voice_name
from ui_theme import theme

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))
PERMISSIONS = (("all", "Todos"), ("subs", "Subs, VIPs y mods"), ("mods", "Solo mods"))
MIC_MODES = (("off", "Apagado"), ("push", "Pulsar para hablar"), ("always", "Siempre escuchando"))
WHISPER_MODELS = (("base", "Rápido (base, ~150 MB)"), ("small", "Equilibrado (small, ~500 MB)"),
                  ("medium", "Preciso (medium, ~1.5 GB)"))
LANGUAGES = (("es", "Español"), ("en", "Inglés"), ("pt", "Portugués"), ("", "Detectar solo"))
POSITIONS = (("left", "Izquierda"), ("center", "Centro"), ("right", "Derecha"))
PHASES = {"": ("idle", "En espera"), "thinking": ("warn", "Pensando…"), "voice": ("warn", "Preparando la voz…"),
          "speaking": ("ok", "Hablando")}
MIC_STATES = {"off": ("idle", "Apagado"), "ready": ("ok", "Escuchando"), "recording": ("warn", "Grabando…"),
              "transcribing": ("warn", "Pasando a texto…"), "error": ("error", "Error")}


def narrow(cmb):
    """Que un combo con textos largos (voces, micrófonos) no ensanche la página."""
    cmb.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
    cmb.setMinimumContentsLength(14)
    return cmb


def swap(*pages):
    """Páginas que se alternan (como un QStackedWidget, pero cada una con su propio alto)."""
    def show(index):
        for i, page in enumerate(pages):
            page.setVisible(i == index)
    return show


class LevelMeter(QWidget):
    """Vúmetro del micrófono: renglón de bloques como el de un equipo de audio."""

    BLOCKS = 24

    def __init__(self, parent=None):
        super().__init__(parent)
        self.value = 0.0
        self.setFixedHeight(12)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        theme.changed.connect(lambda _: self.update())

    def sizeHint(self):
        return QSize(220, 12)

    def set_value(self, value):
        value = max(0.0, min(1.0, value))
        if abs(value - self.value) > 0.01:
            self.value = value
            self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        gap = 2
        w = (self.width() - gap * (self.BLOCKS - 1)) / self.BLOCKS
        lit = round(self.value * self.BLOCKS)
        for i in range(self.BLOCKS):
            if i < lit:
                color = theme.color("shu" if i >= self.BLOCKS * 0.8 else "ink_2")
            else:
                color = theme.color("line")
            p.fillRect(QRectF(i * (w + gap), 0, w, self.height()), color)
        p.end()


class AiCharUI(QObject):
    """Arma las pestañas de Personajes IA. `hub` es la ventana principal (StreamerHub)."""

    _test_done = Signal(bool, str)
    _core_done = Signal(str)

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.engine = hub.aichar
        self.mic = hub.aichar_mic
        self.cfg = self.engine.settings
        self.current_id = None
        self._loading = False
        self._pip = None
        self.engine.log.connect(self._log)
        self.engine.exchange.connect(self._on_exchange)
        self.engine.phase_changed.connect(self._on_phase)
        self.engine.queue_changed.connect(self._on_queue)
        self.mic.state_changed.connect(self._on_mic_state)
        self.mic.level.connect(self._on_mic_level)
        self.mic.log.connect(self._log)
        self.mic.heard.connect(self._on_heard)
        self.hub.tts_engine.voices_changed.connect(lambda _: self._fill_voices())
        self._test_done.connect(self._on_test_done)
        self._core_done.connect(self._on_core_done)

    # --- utilidades ---
    def _save(self, resend=False):
        self.hub.schedule_settings_save()
        if resend:
            self.engine.send_state()

    def _check(self, text, cfg, key, default=True, resend=False):
        cb = QCheckBox(text)
        cb.setChecked(bool(cfg.get(key, default)))
        cb.toggled.connect(lambda v: (cfg.__setitem__(key, v), self._save(resend)))
        return cb

    def _spin(self, cfg, key, lo, hi, suffix="", special=None, default=0):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        if suffix:
            sp.setSuffix(suffix)
        if special:
            sp.setSpecialValueText(special)
        sp.setValue(int(cfg.get(key, default)))
        sp.valueChanged.connect(lambda v: (cfg.__setitem__(key, v), self._save()))
        return sp

    def _line(self, cfg, key, placeholder="", password=False, as_list=False):
        value = cfg.get(key, "")
        inp = QLineEdit(", ".join(value) if as_list else str(value or ""))
        inp.setPlaceholderText(placeholder)
        if password:
            inp.setEchoMode(QLineEdit.Password)

        def store():
            text = inp.text().strip()
            cfg[key] = [t.strip() for t in text.split(",") if t.strip()] if as_list else text
            self._save()
        inp.editingFinished.connect(store)
        return inp

    def _combo(self, options, current, on_change):
        cmb = narrow(QComboBox())
        for value, text in options:
            cmb.addItem(text, value)
        cmb.setCurrentIndex(max(0, cmb.findData(current)))
        cmb.currentIndexChanged.connect(lambda _: on_change(cmb.currentData()))
        return cmb

    # ------------------------------------------------------------------
    # Panel
    # ------------------------------------------------------------------
    def create_page(self):
        body, lay = ui.page_body()

        live = ui.Panel("En escena", actions=[
            ui.button("Vaciar cola", "ghost", "small", on_click=lambda: self.engine.stop(clear=True)),
        ])
        self.lbl_phase = ui.status_text()
        live.add(self.lbl_phase)
        self.list_queue = QListWidget()
        self.list_queue.setFixedHeight(84)
        self.list_queue.setSelectionMode(QAbstractItemView.NoSelection)
        live.add(self.list_queue)
        self.cb_enabled = QCheckBox("Contestar al chat, al micrófono y a las alertas")
        self.cb_enabled.setChecked(self.engine.enabled)
        self.cb_enabled.toggled.connect(self._set_enabled)
        live.add(ui.button_row(self.cb_enabled, ui.button("Callar", "primary", on_click=self.engine.stop),
                               align="left"))

        talk = ui.Panel("Hablale")
        form = ui.FormGrid()
        self.cmb_talk_char = narrow(QComboBox())
        form.add_row("Personaje", self.cmb_talk_char)
        self.inp_talk = QLineEdit()
        self.inp_talk.setPlaceholderText("Escribí lo que le dirías por micrófono")
        self.inp_talk.returnPressed.connect(lambda: self._talk(direct=False))
        form.add_row("Mensaje", self.inp_talk)
        talk.add(form)
        talk.add(ui.button_row(
            ui.button("Preguntarle", on_click=lambda: self._talk(direct=False)),
            ui.button("Que lo diga tal cual", on_click=lambda: self._talk(direct=True)),
        ))
        talk.add(ui.note("«Que lo diga tal cual» no pasa por la IA: sirve para probar la voz y el overlay."))

        self.list_talk = ui.log_list()
        self.list_talk.setMinimumHeight(220)
        convo = ui.Panel("Conversación", grow=True, actions=[
            ui.button("Olvidar todo", "ghost", "small", on_click=self._forget),
            ui.button("Limpiar", "ghost", "small", on_click=self.list_talk.clear),
        ])
        convo.add(self.list_talk, 1)

        mic = ui.Panel("Micrófono")
        self.seg_mic = ui.Segmented(MIC_MODES, self.cfg["mic"].get("mode", "off"))
        self.seg_mic.changed.connect(self._set_mic_mode)
        mic.add(self.seg_mic)
        self.meter = LevelMeter()
        mic.add(self.meter)
        self.lbl_mic = ui.status_text()
        mic.add(self.lbl_mic)
        self.btn_push = ui.button("Hablar", "primary", on_click=self._push, checkable=True)
        mic.add(ui.button_row(self.btn_push))
        mic.add(ui.note("Para hablar con una tecla, asigná «Personajes IA: Pulsar para hablar» en el Control Deck: "
                        "la primera vez empieza a grabar y la segunda lo manda."))

        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("aichar"))
        obs.add(ui.note("Fuente de navegador de pantalla completa (1920×1080) con «Controlar el audio desde OBS» "
                        "activado: la voz sale por el overlay. Cada personaje tiene también su link propio "
                        "en Personajes, para ubicarlo a mano."))

        self.list_log = ui.log_list(130)
        log = ui.Panel("Actividad", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)

        lay.addLayout(ui.columns([live, talk, convo], [mic, obs, log], stretches=[3, 2]))
        self._fill_talk_chars()
        self._on_phase(self.engine.phase)
        self._on_queue([])
        self._on_mic_state(self.mic.state)
        return body

    def _set_enabled(self, value):
        self.engine.set_enabled(value)
        self._save()
        self.restart_mic()     # apagada, el micrófono se cierra; prendida, vuelve a abrirse
        self.hub.refresh_tool_states()

    def _show_usage(self):
        if hasattr(self, "lbl_usage"):
            cap = int(self.cfg.get("max_per_hour", 0) or 0)
            used = self.engine.calls_last_hour()
            text = f"{used} en la última hora" + (f" de {cap}" if cap else "") + \
                   f" · {self.engine.calls_total} desde que abriste la app"
            ui.set_status_text(self.lbl_usage, "warn" if cap and used >= cap else "idle", text)

    def sync_enabled(self):
        if hasattr(self, "cb_enabled"):
            self.cb_enabled.blockSignals(True)
            self.cb_enabled.setChecked(self.engine.enabled)
            self.cb_enabled.blockSignals(False)
        self.restart_mic()     # prendida o apagada desde el Deck: el micrófono sigue al estado

    def _fill_talk_chars(self):
        if not hasattr(self, "cmb_talk_char"):
            return
        keep = self.cmb_talk_char.currentData()
        self.cmb_talk_char.blockSignals(True)
        self.cmb_talk_char.clear()
        for c in self.engine.active():
            self.cmb_talk_char.addItem(c.get("name") or "(sin nombre)", c["id"])
        idx = self.cmb_talk_char.findData(keep)
        if idx < 0 and self.engine.main():
            idx = self.cmb_talk_char.findData(self.engine.main()["id"])
        self.cmb_talk_char.setCurrentIndex(max(0, idx))
        self.cmb_talk_char.blockSignals(False)

    def _talk(self, direct):
        char = self.engine.find(self.cmb_talk_char.currentData())
        text = self.inp_talk.text().strip()
        if char is None:
            self._log("△ No hay ningún personaje en escena (Personajes → «En escena»)")
            return
        if text and self.engine.ask(char, "Streamer", text, source="panel", direct=direct):
            self.inp_talk.clear()

    def _forget(self):
        self.engine.forget()
        self._log("○ Los personajes olvidaron la conversación")

    def _on_exchange(self, ex):
        if not hasattr(self, "list_talk"):
            return
        if ex["kind"] == "in":
            line = f"@{ex['who']} → {ex['char']}: {ex['text']}"
        elif ex["kind"] == "out":
            face = f" [{ex['expression']}]" if ex.get("expression") else ""
            line = f"{ex['char']}{face}: {ex['text']}"
        else:
            line = f"× {ex['char']} no pudo contestar: {ex['text']}"
        ui.append_log(self.list_talk, line, limit=300)

    def _on_phase(self, phase):
        if hasattr(self, "lbl_phase"):
            state, text = PHASES.get(phase, PHASES[""])
            if phase and self.engine.current:
                text = f"{self.engine.current['name']}: {text.lower()}"
            ui.set_status_text(self.lbl_phase, state, text)

    def _on_queue(self, items):
        if hasattr(self, "list_queue"):
            self.list_queue.clear()
            for item in items or ["La cola está vacía."]:
                self.list_queue.addItem(item)

    # --- micrófono ---
    def _set_mic_mode(self, mode):
        self.cfg["mic"]["mode"] = mode
        self._save()
        self.restart_mic()

    def restart_mic(self):
        if not self.engine.enabled:
            # Con la herramienta apagada no se escucha ni se transcribe nada
            self.mic.stop()
            return
        error = self.mic.start()
        if error:
            self._log(f"× {error}")
            if hasattr(self, "lbl_mic"):
                ui.set_status_text(self.lbl_mic, "error", error)
        elif self.mic.mode != "off":
            self.mic.warm_up()

    def _push(self):
        if self.mic.mode != "push":
            self.btn_push.setChecked(False)
            ui.set_status_text(self.lbl_mic, "warn", "Elegí «Pulsar para hablar» primero.")
            return
        if self.btn_push.isChecked():
            if not self.mic.push_start():
                self.btn_push.setChecked(False)
        else:
            self.mic.push_stop()

    def _on_mic_state(self, state):
        if not hasattr(self, "lbl_mic"):
            return
        st, text = MIC_STATES.get(state, MIC_STATES["off"])
        if state == "ready" and self.mic.mode == "push":
            text = "Listo: tocá Hablar"
        ui.set_status_text(self.lbl_mic, st, text)
        self.btn_push.setEnabled(self.mic.mode == "push" and state in ("ready", "recording"))
        self.btn_push.blockSignals(True)
        self.btn_push.setChecked(state == "recording" and self.mic.mode == "push")
        self.btn_push.setText("Mandar" if state == "recording" and self.mic.mode == "push" else "Hablar")
        self.btn_push.blockSignals(False)
        if state in ("off", "error"):
            self.meter.set_value(0)

    def _on_mic_level(self, value):
        if hasattr(self, "meter"):
            self.meter.set_value(value)

    def _on_heard(self, text):
        self._log(f"○ Dijiste: {text}")
        need = self.mic.mode == "always" and self.cfg["mic"].get("need_name", True)
        self.engine.handle_mic(text, need_name=need)

    # ------------------------------------------------------------------
    # Personajes
    # ------------------------------------------------------------------
    def create_characters_page(self):
        body, lay = ui.page_body()

        roster = ui.Panel("Personajes", grow=True)
        self.list_chars = QListWidget()
        self.list_chars.setMinimumHeight(260)
        self.list_chars.currentItemChanged.connect(lambda item, _prev: self._select(item.data(Qt.UserRole)
                                                                                     if item else None))
        roster.add(self.list_chars, 1)
        roster.add(ui.button_row(
            ui.button("Nuevo", "primary", on_click=self._new_char),
            ui.button("Duplicar", on_click=self._dup_char),
            ui.button("Borrar", "danger", on_click=self._del_char),
        ))
        roster.add(ui.note("Los marcados con ○ están en escena: aparecen en OBS y contestan."))

        # Datos
        who = ui.Panel("Personaje")
        form = ui.FormGrid()
        self.inp_name = QLineEdit()
        self.inp_name.editingFinished.connect(lambda: self._set("name", self.inp_name.text().strip() or "Sin nombre"))
        form.add_row("Nombre", self.inp_name)
        self.inp_aliases = QLineEdit()
        self.inp_aliases.setPlaceholderText("apodos separados por coma")
        self.inp_aliases.editingFinished.connect(lambda: self._set("aliases", self.inp_aliases.text().strip()))
        form.add_row("Apodos", self.inp_aliases, hint="Si el chat lo nombra, contesta (si está activado en IA y chat).")
        self.inp_command = QLineEdit()
        self.inp_command.setPlaceholderText("!pato")
        self.inp_command.editingFinished.connect(lambda: self._set("command", self.inp_command.text().strip().lower()))
        form.add_row("Comando", self.inp_command)
        self.cb_active = QCheckBox("En escena")
        self.cb_active.toggled.connect(lambda v: self._set("active", v, resend=True))
        self.cb_main = QCheckBox("Principal (micrófono, comando general y alertas)")
        self.cb_main.toggled.connect(self._set_main)
        form.add_full(self.cb_active)
        form.add_full(self.cb_main)
        who.add(form)

        mind = ui.Panel("Personalidad")
        self.txt_personality = QPlainTextEdit()
        self.txt_personality.setPlaceholderText("Quién es, cómo habla, qué le gusta, qué odia, sus muletillas…")
        self.txt_personality.setMinimumHeight(130)
        self.txt_personality.textChanged.connect(
            lambda: self._set("personality", self.txt_personality.toPlainText(), quiet=True))
        mind.add(self.txt_personality)
        mind.add(ui.note("Cuanto más concreta, mejor: «habla como un pirata viejo, odia a las gaviotas "
                         "y exagera todo» funciona mejor que «gracioso»."))

        voice = ui.Panel("Voz")
        form = ui.FormGrid()
        self.cmb_voice = narrow(QComboBox())
        self.cmb_voice.currentIndexChanged.connect(lambda _: self._set("voice", self.cmb_voice.currentData() or ""))
        form.add_row("Voz", self.cmb_voice)
        self.sp_volume = QSpinBox()
        self.sp_volume.setRange(0, 100)
        self.sp_volume.setSuffix(" %")
        self.sp_volume.valueChanged.connect(lambda v: self._set("volume", v))
        self.sp_rate = QSpinBox()
        self.sp_rate.setRange(-10, 10)
        self.sp_rate.valueChanged.connect(lambda v: self._set("rate", v))
        form.add_row("Volumen", self.sp_volume)
        form.add_row("Velocidad", self.sp_rate, hint="De -10 (lenta) a 10 (rápida).")
        voice.add(form)
        voice.add(ui.button_row(ui.button("Probar voz", on_click=self._test_voice)))
        voice.add(ui.note("Son las voces de Texto a voz (de Windows, neuronales o en línea). Se escucha por "
                          "el overlay de OBS o por la salida elegida en IA y chat (y en la «Vista previa» "
                          "con el sonido activado)."))

        # Apariencia
        look = ui.Panel("Apariencia")
        self.seg_kind = ui.Segmented([("png", "Imagen PNG"), ("live2d", "Live2D")], "png")
        self.seg_kind.changed.connect(self._set_kind)
        look.add(self.seg_kind)
        png, l2d = self._png_editor(), self._live2d_editor()
        look.add(png)
        look.add(l2d)
        self.show_kind = swap(png, l2d)
        self.show_kind(0)
        look.add(ui.hrule())
        form = ui.FormGrid()
        self.seg_pos = ui.Segmented(POSITIONS, "right")
        self.seg_pos.changed.connect(lambda v: self._set("position", v, resend=True))
        form.add_row("Posición", self.seg_pos)
        self.sp_height = QSpinBox()
        self.sp_height.setRange(120, 1080)
        self.sp_height.setSingleStep(20)
        self.sp_height.setSuffix(" px")
        self.sp_height.valueChanged.connect(lambda v: self._set("height", v, resend=True))
        self.sp_bounce = QSpinBox()
        self.sp_bounce.setRange(0, 300)
        self.sp_bounce.setSuffix(" %")
        self.sp_bounce.valueChanged.connect(lambda v: self._set("bounce", v, resend=True))
        form.add_row("Alto", self.sp_height, hint="En una pantalla de 1080 de alto.")
        form.add_row("Rebote", self.sp_bounce, hint="Cuánto salta al hablar (0 = quieto).")
        self.cb_mirror = QCheckBox("Espejar (mirar para el otro lado)")
        self.cb_mirror.toggled.connect(lambda v: self._set("mirror", v, resend=True))
        form.add_full(self.cb_mirror)
        look.add(form)
        self.link_char = ui.CopyField("")
        look.add(ui.field_label("Link para OBS solo de este personaje"))
        look.add(self.link_char)

        self.editor = [who, mind, voice, look]
        lay.addLayout(ui.columns([roster], [who], stretches=[2, 3]))
        lay.addLayout(ui.columns([mind, voice], [look], stretches=[1, 1]))
        self._fill_voices()
        self._fill_chars()
        return body

    def _png_editor(self):
        w = QWidget()
        form = ui.FormGrid()
        w.setLayout(form)
        self.png_fields = {}
        for key, text, hint in (("idle", "Boca cerrada", "La imagen de siempre (PNG con fondo transparente)."),
                                ("talk", "Boca abierta", "Opcional: se alterna con la otra mientras habla.")):
            field = QLineEdit()
            field.setReadOnly(True)
            field.setPlaceholderText("Sin imagen")
            self.png_fields[key] = field
            row = ui.inline(field, ui.button("Elegir…", on_click=lambda _=False, k=key: self._pick_image(k)),
                            ui.button("Quitar", "ghost", on_click=lambda _=False, k=key: self._clear_image(k)),
                            spacing=6, stretch_end=False)
            form.add_row(text, row, hint=hint)
        form.add_spacing(4)
        form.add_full(ui.field_label("Expresiones"))
        self.list_expr = QListWidget()
        self.list_expr.setFixedHeight(92)
        form.add_full(self.list_expr)
        self.inp_expr = QLineEdit()
        self.inp_expr.setPlaceholderText("nombre, por ejemplo: enojado")
        form.add_full(ui.inline(self.inp_expr, ui.button("Agregar con imagen…", on_click=self._add_expression),
                                spacing=6, stretch_end=False))
        form.add_full(ui.button_row(
            ui.button("Boca abierta de la elegida…", on_click=self._expression_talk),
            ui.button("Quitar", "ghost", on_click=self._del_expression)))
        form.add_full(ui.note("La IA elige la expresión según lo que dice. Sin imagen propia de boca abierta, "
                              "la expresión solo rebota."))
        return w

    def _live2d_editor(self):
        w = QWidget()
        form = ui.FormGrid()
        w.setLayout(form)
        self.inp_model = QLineEdit()
        self.inp_model.setReadOnly(True)
        self.inp_model.setPlaceholderText("Sin modelo")
        form.add_row("Modelo", ui.inline(self.inp_model, ui.button("Elegir .model3.json…", on_click=self._pick_model),
                                         spacing=6, stretch_end=False))
        self.inp_mouth = QLineEdit()
        self.inp_mouth.editingFinished.connect(self._set_mouth)
        form.add_row("Parámetro de la boca", self.inp_mouth, hint="Casi siempre ParamMouthOpenY.")
        self.lbl_l2d_expr = ui.label("", "muted", wrap=True)
        form.add_row("Expresiones", self.lbl_l2d_expr)
        self.lbl_core = ui.status_text()
        self.btn_core = ui.button("Bajar el motor de Live2D", on_click=self._download_core)
        form.add_row("Motor", ui.inline(self.btn_core, self.lbl_core, spacing=8))
        form.add_full(ui.note("Modelos de Cubism 3 o 4 (los de VTube Studio). Se copian solo los archivos que "
                              "usa el modelo. El motor de Live2D (Cubism Core) es de Live2D Inc. y tiene su propia "
                              "licencia: se baja una sola vez desde su sitio y queda en tu PC. Al bajarlo aceptás "
                              f"su licencia ({aichar.CUBISM_LICENSE_URL})."))
        self._show_core()
        return w

    def _show_core(self):
        if aichar.has_cubism_core():
            ui.set_status_text(self.lbl_core, "ok", "Instalado")
            self.btn_core.setText("Volver a bajar")
        else:
            ui.set_status_text(self.lbl_core, "warn", "Falta: sin él los modelos Live2D no se ven")

    def _download_core(self):
        self.btn_core.setEnabled(False)
        ui.set_status_text(self.lbl_core, "idle", "Bajando…")

        def run():
            try:
                aichar.download_cubism_core()
                self._core_done.emit("")
            except ValueError as e:
                self._core_done.emit(str(e))
        threading.Thread(target=run, daemon=True, name="cubism-core").start()

    def _on_core_done(self, error):
        self.btn_core.setEnabled(True)
        if error:
            ui.set_status_text(self.lbl_core, "error", error)
            return
        self._show_core()
        self._log("○ Motor de Live2D instalado")
        self.engine.send_state()   # que el overlay vuelva a intentar cargar los modelos

    # --- lista de personajes ---
    def _fill_chars(self, select=None):
        if not hasattr(self, "list_chars"):
            return
        select = select or self.current_id
        self.list_chars.blockSignals(True)
        self.list_chars.clear()
        main = self.engine.main()
        for c in self.engine.characters:
            mark = "○" if c.get("active") else " "
            star = "  · principal" if main is not None and c is main else ""
            item = QListWidgetItem(f"{mark} {c.get('name') or '(sin nombre)'}{star}")
            item.setData(Qt.UserRole, c["id"])
            self.list_chars.addItem(item)
        self.list_chars.blockSignals(False)
        ids = [c["id"] for c in self.engine.characters]
        if select not in ids:
            select = ids[0] if ids else None
        if select:
            self.list_chars.setCurrentRow(ids.index(select))
        self._select(select)
        self._fill_talk_chars()

    def _char(self):
        return self.engine.find(self.current_id)

    def _select(self, char_id):
        self.current_id = char_id
        char = self._char()
        if not hasattr(self, "editor"):
            return
        for panel in self.editor:
            panel.setEnabled(char is not None)
        if char is None:
            return
        self._loading = True
        self.inp_name.setText(char.get("name", ""))
        self.inp_aliases.setText(char.get("aliases", ""))
        self.inp_command.setText(char.get("command", ""))
        self.cb_active.setChecked(bool(char.get("active")))
        main = self.engine.main()
        self.cb_main.setChecked(main is char)
        self.txt_personality.setPlainText(char.get("personality", ""))
        self._fill_voices()
        self.sp_volume.setValue(int(char.get("volume", 100)))
        self.sp_rate.setValue(int(char.get("rate", 0)))
        kind = char.get("kind", "png")
        self.seg_kind.set_current(kind)
        self.show_kind(1 if kind == "live2d" else 0)
        images = char.setdefault("images", {"idle": "", "talk": ""})
        for key, field in self.png_fields.items():
            field.setText(images.get(key, ""))
        self._fill_expressions()
        l2d = char.setdefault("live2d", {"model": "", "mouth": "ParamMouthOpenY", "expressions": []})
        self.inp_model.setText(l2d.get("model", ""))
        self.inp_mouth.setText(l2d.get("mouth") or "ParamMouthOpenY")
        exps = l2d.get("expressions") or []
        self.lbl_l2d_expr.setText(", ".join(exps) if exps else "El modelo no trae expresiones.")
        self.seg_pos.set_current(char.get("position", "right"))
        self.sp_height.setValue(int(char.get("height", 480)))
        self.sp_bounce.setValue(int(char.get("bounce", 100)))
        self.cb_mirror.setChecked(bool(char.get("mirror")))
        self.link_char.setText(tool_url("aichar", f"/?char={char['id']}"))
        self._loading = False

    def _set(self, key, value, resend=False, quiet=False):
        char = self._char()
        if self._loading or char is None or char.get(key) == value:
            return
        char[key] = value
        self._save(resend or key in ("name", "active"))
        if key in ("name", "active") and not quiet:
            self._fill_chars()

    def _set_main(self, value):
        char = self._char()
        if self._loading or char is None:
            return
        if value:
            self.cfg["main"] = char["id"]
        elif self.cfg.get("main") == char["id"]:
            self.cfg["main"] = ""
        self._save()
        self._fill_chars()

    def _new_char(self):
        char = aichar.new_character()
        self.engine.characters.append(char)
        self._save(resend=True)
        self._fill_chars(char["id"])
        self.inp_name.setFocus()
        self.inp_name.selectAll()

    def _dup_char(self):
        char = self._char()
        if char is None:
            return
        twin = copy.deepcopy(char)
        twin["id"] = aichar.new_character()["id"]
        twin["name"] = f"{char.get('name', '')} (copia)"
        twin["command"] = ""
        # Las imágenes siguen apuntando a la carpeta del original: se copian aparte para poder borrarlo
        twin["images"] = {"idle": "", "talk": ""}
        twin["expressions"] = []
        twin["live2d"] = {"model": "", "mouth": char.get("live2d", {}).get("mouth", "ParamMouthOpenY"),
                          "expressions": []}
        self.engine.characters.append(twin)
        self._save(resend=True)
        self._fill_chars(twin["id"])

    def _del_char(self):
        char = self._char()
        if char is None:
            return
        answer = QMessageBox.question(self.hub, "Borrar personaje",
                                      f"¿Borrar a {char.get('name')}? Se borran también sus imágenes copiadas "
                                      "(los archivos originales quedan donde estaban).")
        if answer != QMessageBox.Yes:
            return
        self.engine.characters.remove(char)
        self.engine.forget(char["id"])
        aichar.remove_files(char["id"])
        if self.cfg.get("main") == char["id"]:
            self.cfg["main"] = ""
        self.current_id = None
        self._save(resend=True)
        self._fill_chars()

    # --- voz ---
    def _fill_voices(self):
        if not hasattr(self, "cmb_voice"):
            return
        char = self._char()
        current = (char or {}).get("voice", "")
        self.cmb_voice.blockSignals(True)
        self.cmb_voice.clear()
        self.cmb_voice.addItem("La predeterminada del TTS", "")
        for v in self.hub.tts_engine.voice_list():
            self.cmb_voice.addItem(short_voice_name(v["name"]) + f"  ·  {v['name']}", v["name"])
        idx = self.cmb_voice.findData(current)
        if idx < 0 and current:
            self.cmb_voice.addItem(f"{current} (no está instalada)", current)
            idx = self.cmb_voice.count() - 1
        self.cmb_voice.setCurrentIndex(max(0, idx))
        self.cmb_voice.blockSignals(False)

    def _test_voice(self):
        char = self._char()
        if char is not None:
            self.engine.ask(char, "Prueba", f"Hola, soy {char.get('name', 'yo')}. ¿Se me escucha bien?",
                            source="panel", direct=True)

    # --- apariencia ---
    def _set_kind(self, kind):
        self.show_kind(1 if kind == "live2d" else 0)
        self._set("kind", kind, resend=True)

    def _pick_file(self, title, pattern):
        path, _ = QFileDialog.getOpenFileName(self.hub, title, "", pattern)
        return path

    def _pick_image(self, key):
        char = self._char()
        path = self._pick_file("Elegir imagen", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path or char is None:
            return
        try:
            value = aichar.copy_image(char["id"], path, key)
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        char.setdefault("images", {})[key] = value
        self.png_fields[key].setText(value)
        self._save(resend=True)
        self._warn_opaque(path)

    def _warn_opaque(self, path):
        if not aichar.has_transparency(path):
            QMessageBox.information(
                self.hub, "Imagen sin fondo transparente",
                "Esta imagen no tiene partes transparentes, así que en OBS se va a ver con su fondo "
                "(un recuadro blanco o del color que traiga).\n\nUsá un PNG con fondo transparente. Si "
                "lo bajaste de internet, muchas veces el «fondo a cuadritos» está pintado: pasalo por un "
                "quitafondos (remove.bg, Photoshop, etc.) y volvé a cargarlo.")

    def _clear_image(self, key):
        char = self._char()
        if char is not None:
            char.setdefault("images", {})[key] = ""
            self.png_fields[key].setText("")
            self._save(resend=True)

    def _fill_expressions(self):
        self.list_expr.clear()
        for e in (self._char() or {}).get("expressions", []):
            talk = " + boca abierta" if e.get("talk") else ""
            self.list_expr.addItem(f"{e.get('name')}{talk}")

    def _add_expression(self):
        char = self._char()
        name = self.inp_expr.text().strip().lower()
        if char is None:
            return
        if not name:
            QMessageBox.information(self.hub, "Expresión", "Primero escribí el nombre de la expresión.")
            return
        path = self._pick_file(f"Imagen de «{name}»", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path:
            return
        try:
            value = aichar.copy_image(char["id"], path, f"exp_{name}")
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        self._warn_opaque(path)
        exps = char.setdefault("expressions", [])
        found = next((e for e in exps if e.get("name") == name), None)
        if found:
            found["idle"] = value
        else:
            exps.append({"name": name, "idle": value, "talk": ""})
        self.inp_expr.clear()
        self._fill_expressions()
        self._save(resend=True)

    def _expression_talk(self):
        char = self._char()
        row = self.list_expr.currentRow()
        if char is None or row < 0:
            QMessageBox.information(self.hub, "Expresión", "Elegí una expresión de la lista.")
            return
        exp = char["expressions"][row]
        path = self._pick_file(f"Boca abierta de «{exp['name']}»", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path:
            return
        try:
            exp["talk"] = aichar.copy_image(char["id"], path, f"exp_{exp['name']}_talk")
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        self._warn_opaque(path)
        self._fill_expressions()
        self._save(resend=True)

    def _del_expression(self):
        char = self._char()
        row = self.list_expr.currentRow()
        if char is not None and row >= 0:
            del char["expressions"][row]
            self._fill_expressions()
            self._save(resend=True)

    def _pick_model(self):
        char = self._char()
        path = self._pick_file("Elegir modelo Live2D", "Modelo Live2D (*.model3.json)")
        if not path or char is None:
            return
        try:
            model, exps = aichar.copy_live2d(char["id"], path)
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Live2D", str(e))
            return
        l2d = char.setdefault("live2d", {})
        l2d["model"] = model
        l2d["expressions"] = exps
        self._save(resend=True)
        self._select(char["id"])

    def _set_mouth(self):
        char = self._char()
        if char is not None and not self._loading:
            char.setdefault("live2d", {})["mouth"] = self.inp_mouth.text().strip() or "ParamMouthOpenY"
            self._save(resend=True)

    # ------------------------------------------------------------------
    # IA y chat
    # ------------------------------------------------------------------
    def create_ai_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()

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

        lay.addLayout(ui.columns([brain, rules], [chat, mic], stretches=[1, 1]))
        return body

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

    # ------------------------------------------------------------------
    # Vista previa (al costado) y ayuda
    # ------------------------------------------------------------------
    def create_preview_page(self):
        body, lay = ui.page_body(scroll=False)
        self.cb_preview_sound = QCheckBox("Con sonido")
        self.cb_preview_sound.setToolTip("Apagalo si también tenés OBS abierto: se escucharía doble.")
        lay.addWidget(self.cb_preview_sound)
        self.view = self.hub.make_preview_view(autoplay=True)
        self.preview_entry = self.hub.register_preview(self.view, "aichar")
        # register_preview agrega "?preview=1" al final: el "&_=" lo deja como valor de relleno
        self.cb_preview_sound.toggled.connect(
            lambda v: self.hub.change_preview(self.preview_entry, "/?preview=1&sound=1&_=" if v else "/"))
        lay.addWidget(self.hub.preview_frame(self.view), 1)
        return body

    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.steps([
            "En **IA y chat**, elegí Gemini u OpenAI, pegá tu clave y tocá **Probar conexión**.",
            "En **Personajes**, armá el tuyo: nombre, comando, personalidad, voz y apariencia (PNG o Live2D).",
            "En OBS: agregá una *Fuente de navegador* de pantalla completa con el **Link para OBS** del **Panel** "
            "y activá "
            "«Controlar el audio desde OBS».",
            "Probá desde el **Panel** con «Hablale». Después, el chat le habla con su comando o nombrándolo.",
        ])
        doc.heading("Qué escucha")
        doc.bullets([
            "**Chat**: el comando del personaje (`!pato hola`), el comando general (`!ia`, al principal), "
            "nombrarlo, o un mensaje al azar cada tanto.",
            "**Escuchar el chat**: cada tantos segundos (lo elegís en IA y chat) el principal lee todo lo que "
            "se escribió en ese rato y lo comenta, aunque nadie lo nombre.",
            "**Micrófono**: *pulsar para hablar* (botón o tecla del Control Deck) o *siempre escuchando* "
            "(contesta si nombrás a un personaje). Se pasa a texto en tu compu con faster-whisper.",
            "**Alertas**: el principal puede comentar subs, regalos, donaciones y raids.",
        ])
        doc.heading("Apariencia")
        doc.bullets([
            "**PNG**: una imagen quieta y, si querés, otra con la boca abierta; rebota con el volumen de la voz. "
            "Con **expresiones** (enojado, feliz…) la IA elige la cara según lo que dice.",
            "**Live2D**: elegí el `.model3.json`; la boca se mueve con la voz y la IA usa las expresiones del modelo.",
            "Cada personaje tiene su link propio (`?char=`) para ubicarlo donde quieras en OBS. No uses ese link "
            "y el general a la vez para el mismo personaje: hablaría dos veces.",
            "Con «Mostrar a los personajes solo mientras hablan» aparecen con la voz y se van con el globo "
            "(en la vista previa quedan tenues para poder ubicarlos).",
        ])
        doc.heading("Por dónde suena")
        doc.bullets([
            "Normalmente la voz sale por la fuente de navegador de OBS.",
            "En **IA y chat → Salida del audio** podés elegir una salida de Windows (otros auriculares, un "
            "cable virtual): la voz suena desde la app y el overlay solo mueve la boca. Para que se escuche en "
            "el stream, capturá esa salida en OBS.",
        ])
        doc.note("Uno habla por vez: lo demás espera en la cola. «Callar» corta al que está hablando y el "
                 "Control Deck tiene acciones para callar, encender o apagar y pulsar para hablar.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def _log(self, line):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line if line.startswith("[") else f"· {line}", limit=300)
