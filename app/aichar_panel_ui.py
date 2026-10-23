"""Personajes IA → Panel: en vivo, hablarle a un personaje, micrófono y registro."""
from __future__ import annotations


from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QLineEdit,
    QListWidget,
)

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


class AiCharPanelMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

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
        # «Callar» es de pánico: rojo, y habilitado solo mientras alguien piensa, habla o espera en la cola
        self.btn_stop = ui.button("Callar", "danger", on_click=self.engine.stop,
                                  tooltip="Corta al personaje que está hablando")
        live.add(ui.button_row(self.cb_enabled, self.btn_stop, align="left"))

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
            self._sync_stop()

    def _on_queue(self, items):
        if hasattr(self, "list_queue"):
            self.list_queue.clear()
            for item in items or ["La cola está vacía."]:
                self.list_queue.addItem(item)
            self._queued = bool(items)
            self._sync_stop()

    def _sync_stop(self):
        if hasattr(self, "btn_stop"):
            self.btn_stop.setEnabled(bool(self.engine.phase) or getattr(self, "_queued", False))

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
        st, text = MIC_STATES.get(state, MIC_STATES["off"])
        if getattr(self.hub, "mic_badge", None) is not None:
            self.hub.set_status("aichar_mic", st, text)
            self.hub.mic_badge.setVisible(state != "off")
        if not hasattr(self, "lbl_mic"):
            return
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
