"""Componentes de interfaz gráfica (PySide6) para el Control Deck.

Siguen el sistema de diseño de la app (ui_theme.py / ui_kit.py): estilo japonés de los 90,
sobrio. Las teclas del Deck se dibujan como teclas físicas de un equipo: cara, borde
inferior, leyenda con la hotkey y una luz ON/OFF para los toggles.
"""

from __future__ import annotations

import sys
import time
from concurrent.futures import ThreadPoolExecutor

from PySide6.QtCore import (
    QObject,
    Qt,
    Signal,
    Slot,
)
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QDialog,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLineEdit,
    QListWidget,
    QSpinBox,
    QStackedWidget,
    QTableWidget,
    QTableWidgetItem,
    QWidget,
)

from deck import (
    DECK_PAGES,
    DECK_PER_PAGE,
)
import ui_kit as ui
from deck_obs_worker import (WinHotKeyFilter, OBSWorkerSignals, OBSWorker)  # noqa: F401
from deck_dialogs import (_dialog_layout, _save_cancel_buttons, KeyCaptureDialog, DeckButtonDialog, EventRuleDialog)  # noqa: F401
from deck_key import (DeckButtonWidget)  # noqa: F401



# Nombres para la tabla de reglas por evento
EVENT_NAMES = {
    "any": "Cualquiera", "sub": "Suscripción", "resub": "Resub", "gift": "Regalo",
    "bits": "Bits", "donation": "Donación", "raid": "Raid", "follow": "Follow", "other": "Otro",
}
PLATFORM_NAMES = {"any": "Todas", "twitch": "Twitch", "kick": "Kick", "tiktok": "TikTok", "youtube": "YouTube"}

class DeckUI(QObject):
    """Pestañas del Control Deck: botonera, conexión con OBS y reglas por evento. `hub` es la ventana principal."""

    # Lo que manda el hilo de OBS para correr en el de la interfaz (ver run_obs_in_background)
    _on_main_thread = Signal(object)

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self._obs_pool = None
        self._on_main_thread.connect(self._run_on_main_thread)
        self.known_scenes = []
        self.known_sources_map = {}
        self.known_inputs = []
        self.deck_btn_widgets = {}

    def run_obs_in_background(self, controller):
        """Las acciones de OBS del Deck y de las reglas van a un hilo propio, una detrás de otra: si OBS
        tarda en contestar (hasta 3 s), la interfaz sigue respondiendo."""
        self._obs_pool = ThreadPoolExecutor(max_workers=1, thread_name_prefix="obs-deck")
        controller.background = self._obs_pool.submit
        controller.deliver = self._on_main_thread.emit
        controller.on_obs_done = self.update_deck_grid_states

    def stop_obs_thread(self):
        if self._obs_pool is not None:
            self._obs_pool.shutdown(wait=False, cancel_futures=True)

    @Slot(object)
    def _run_on_main_thread(self, fn):
        fn()

    def on_deck_sound_feedback(self, toggle_id, state):
        if not self.hub.settings.get("deck", {}).get("sound_feedback", False):
            return
        if sys.platform == "win32":
            try:
                import winsound
                freq = 900 if state else 450
                winsound.Beep(freq, 75)
            except Exception:  # noqa: BLE001, S110 - el pitido es opcional: sin placa de sonido, nada
                pass

    def on_deck_toggle_synced(self, toggle_id, state):
        if toggle_id == "tts.enabled" and hasattr(self.hub.tts_ui, "cb_tts_enabled"):
            self.hub.tts_ui.cb_tts_enabled.blockSignals(True)
            self.hub.tts_ui.cb_tts_enabled.setChecked(state)
            self.hub.tts_ui.cb_tts_enabled.blockSignals(False)
        elif toggle_id == "alerts.enabled" and hasattr(self.hub.alerts_ui, "cb_alerts_enabled"):
            self.hub.alerts_ui.cb_alerts_enabled.blockSignals(True)
            self.hub.alerts_ui.cb_alerts_enabled.setChecked(state)
            self.hub.alerts_ui.cb_alerts_enabled.blockSignals(False)
        elif toggle_id == "videoshare.enabled" and hasattr(self.hub.videoshare_ui, "cb_vs_enabled"):
            self.hub.videoshare_ui.cb_vs_enabled.blockSignals(True)
            self.hub.videoshare_ui.cb_vs_enabled.setChecked(state)
            self.hub.videoshare_ui.cb_vs_enabled.blockSignals(False)
        elif toggle_id == "tts.read_alerts" and hasattr(self.hub.tts_ui, "cb_tts_read_alerts"):
            self.hub.tts_ui.cb_tts_read_alerts.blockSignals(True)
            self.hub.tts_ui.cb_tts_read_alerts.setChecked(state)
            self.hub.tts_ui.cb_tts_read_alerts.blockSignals(False)
        self.update_deck_grid_states()

    def update_deck_grid_states(self):
        self.hub.refresh_tool_states()
        if not hasattr(self, "deck_btn_widgets"):
            return
        for btn_id, widget in self.deck_btn_widgets.items():
            state = self.hub.deck_controller.get_button_state(btn_id)
            widget.update_view(state)

    def on_deck_button_clicked(self, button_id):
        self.hub.deck_controller.execute_button(button_id)
        self.update_deck_grid_states()

    def on_deck_button_configure(self, button_id):
        buttons = self.hub.settings.get("deck", {}).get("buttons", [])
        btn_data = next((b for b in buttons if b.get("id") == button_id), None)
        if not btn_data:
            return

        actions = self.hub.deck_controller.registry.list_actions()
        dlg = DeckButtonDialog(
            button_data=btn_data,
            actions_list=actions,
            all_buttons=buttons,
            known_scenes=getattr(self, "known_scenes", []),
            known_sources_map=getattr(self, "known_sources_map", {}),
            known_inputs=getattr(self, "known_inputs", []),
            parent=self.hub,
        )
        if dlg.exec() == QDialog.Accepted:
            for idx, b in enumerate(buttons):
                if b.get("id") == button_id:
                    buttons[idx] = dlg.button_data
                    break
            self.hub.schedule_settings_save()
            warnings = self.hub.deck_controller.reload_hotkeys()
            if warnings:
                for w in warnings:
                    self.append_deck_log(w, False)
            if button_id in self.deck_btn_widgets:
                self.deck_btn_widgets[button_id].button_data = dlg.button_data
                self.deck_btn_widgets[button_id].update_view(self.hub.deck_controller.get_button_state(button_id))
            self.append_deck_log(f"Botón #{button_id + 1} actualizado", True)

    def append_deck_log(self, msg, ok=True):
        # Puede llamarse desde hilos del Deck: la señal lo pasa al hilo de la interfaz
        self.hub.deck_log_requested.emit(str(msg), bool(ok))

    def _append_deck_log_now(self, msg, ok):
        if not hasattr(self, "list_deck_log"):
            return
        mark = ui.MARK_OK if ok else ui.MARK_ERROR
        ui.append_log(self.list_deck_log, f"{time.strftime('%H:%M:%S')}  {mark}  {msg}",
                      limit=100, newest_first=True)

    def on_obs_connection_changed(self, ok, msg):
        if ok:
            self.hub.set_status("obs", "ok", "Conectado")
        else:
            self.hub.set_status("obs", "idle", "Desconectado")
        self.append_deck_log(f"[OBS] {msg}", ok)

    def on_obs_data_refreshed(self, scenes, sources_map, inputs):
        self.known_scenes = scenes
        self.known_sources_map = sources_map
        self.known_inputs = inputs

        if hasattr(self, "list_obs_scenes"):
            self.list_obs_scenes.clear()
            for s in scenes:
                self.list_obs_scenes.addItem(s)

        if hasattr(self, "list_obs_inputs"):
            self.list_obs_inputs.clear()
            for i in inputs:
                self.list_obs_inputs.addItem(i)

    def create_deck_dash(self):
        body, lay = ui.page_body()

        top_bar = QHBoxLayout()
        top_bar.setSpacing(10)
        top_bar.addWidget(ui.field_label("OBS"))
        top_bar.addWidget(self.hub.status_badge("obs"))
        top_bar.addWidget(ui.button("Reconectar", size="small", on_click=self.hub.obs_worker.connect_now))
        top_bar.addStretch(1)
        cb_sound = QCheckBox("Aviso sonoro al alternar con hotkey")
        cb_sound.setChecked(bool(self.hub.settings.get("deck", {}).get("sound_feedback", False)))
        cb_sound.toggled.connect(lambda v: (self.hub.settings.setdefault("deck", {}).update({"sound_feedback": v}), self.hub.schedule_settings_save()))
        top_bar.addWidget(cb_sound)
        lay.addLayout(top_bar)

        buttons_cfg = self.hub.settings.get("deck", {}).get("buttons", [])
        self.deck_btn_widgets = {}
        self.deck_pages = QStackedWidget()
        seg_page = ui.Segmented([(str(p), f"Página {p + 1}") for p in range(DECK_PAGES)], "0")
        seg_page.changed.connect(lambda p: self.deck_pages.setCurrentIndex(int(p)))
        keys = ui.Panel("Botonera", actions=[seg_page])

        for page in range(DECK_PAGES):
            grid_host = QWidget()
            grid_layout = QGridLayout(grid_host)
            grid_layout.setContentsMargins(0, 0, 0, 0)
            grid_layout.setSpacing(10)
            for slot in range(DECK_PER_PAGE):
                idx = page * DECK_PER_PAGE + slot
                b_data = next((b for b in buttons_cfg if b.get("id") == idx), None)
                if not b_data:
                    b_data = {"id": idx, "label": f"Botón {idx + 1}", "action_id": "", "hotkey": "", "params": {}}
                    buttons_cfg.append(b_data)

                w = DeckButtonWidget(idx, b_data)
                w.clicked.connect(self.on_deck_button_clicked)
                w.configure_requested.connect(self.on_deck_button_configure)
                self.deck_btn_widgets[idx] = w
                grid_layout.addWidget(w, slot // 4, slot % 4)
            self.deck_pages.addWidget(grid_host)
        keys.add(self.deck_pages)
        keys.add(ui.note("Clic para ejecutar. Clic derecho (o el engranaje de la tecla) para elegir la acción, "
                         "los pasos que le siguen y la hotkey. Las hotkeys funcionan aunque la app esté en "
                         "segundo plano y sin importar qué página se esté viendo."))
        lay.addWidget(keys)

        self.list_deck_log = ui.log_list()
        self.list_deck_log.setMinimumHeight(130)
        log_panel = ui.Panel("Registro de acciones", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_deck_log.clear),
        ])
        log_panel.add(self.list_deck_log, 1)
        lay.addWidget(log_panel, 1)
        self.update_deck_grid_states()
        return body

    def create_deck_obs_dash(self):
        body, lay = ui.page_body()

        conn = ui.Panel("Conexión WebSocket")
        form = ui.FormGrid()
        inp_host = QLineEdit(self.hub.settings.get("obs_host", "localhost"))
        form.add_row("Host", inp_host)

        sp_port = QSpinBox()
        sp_port.setRange(1, 65535)
        sp_port.setValue(int(self.hub.settings.get("obs_port", 4455)))
        form.add_row("Puerto", sp_port)

        inp_pwd = QLineEdit(self.hub.settings.get("obs_password", ""))
        inp_pwd.setEchoMode(QLineEdit.Password)
        inp_pwd.setPlaceholderText("vacío si no tiene contraseña")
        form.add_row("Contraseña", inp_pwd)

        cb_auto = QCheckBox("Reconexión automática")
        cb_auto.setChecked(True)
        cb_auto.toggled.connect(lambda v: setattr(self.hub.obs_worker, "auto_reconnect", v))
        form.add_row("", cb_auto)
        form.add_row("Estado", ui.inline(self.hub.status_badge("obs")))
        conn.add(form)

        def save_and_conn():
            self.hub.settings["obs_host"] = inp_host.text().strip() or "localhost"
            self.hub.settings["obs_port"] = sp_port.value()
            self.hub.settings["obs_password"] = inp_pwd.text()
            self.hub.schedule_settings_save()
            self.hub.obs_worker.connect_now()

        conn.add(ui.button_row(
            ui.button("Guardar y conectar", "primary", on_click=save_and_conn),
            ui.button("Desconectar", on_click=self.hub.obs_worker.disconnect_now),
            ui.button("Refrescar datos", on_click=self.hub.obs_worker.refresh_data),
        ))
        conn.add(ui.note("Habilitá el WebSocket en OBS: Herramientas → Ajustes del servidor WebSocket "
                         "(puerto predeterminado 4455, OBS 28 o posterior)."))

        scenes = ui.Panel("Escenas")
        self.list_obs_scenes = QListWidget()
        self.list_obs_scenes.setMinimumHeight(150)
        for s in getattr(self, "known_scenes", []):
            self.list_obs_scenes.addItem(s)
        scenes.add(self.list_obs_scenes)

        inputs = ui.Panel("Fuentes de audio")
        self.list_obs_inputs = QListWidget()
        self.list_obs_inputs.setMinimumHeight(150)
        for i in getattr(self, "known_inputs", []):
            self.list_obs_inputs.addItem(i)
        inputs.add(self.list_obs_inputs)

        lay.addLayout(ui.columns([conn], [scenes, inputs]))
        return body

    def create_deck_rules_dash(self):
        body, lay = ui.page_body()

        top_row = QHBoxLayout()
        top_row.addWidget(ui.label("Ejecutan una acción cuando llega un evento del stream (sub, raid, regalo…).",
                                   "muted"))
        top_row.addStretch(1)
        top_row.addWidget(ui.button("Nueva regla", "primary", on_click=self.add_new_rule))
        lay.addLayout(top_row)

        self.tbl_deck_rules = QTableWidget()
        self.tbl_deck_rules.setColumnCount(7)
        self.tbl_deck_rules.setHorizontalHeaderLabels([
            "Activa", "Nombre", "Evento", "Plataforma", "Mínimo", "Acción", ""
        ])
        self.tbl_deck_rules.verticalHeader().setVisible(False)
        self.tbl_deck_rules.verticalHeader().setDefaultSectionSize(40)
        self.tbl_deck_rules.setShowGrid(False)
        self.tbl_deck_rules.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tbl_deck_rules.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.tbl_deck_rules.horizontalHeader().setHighlightSections(False)
        self.tbl_deck_rules.horizontalHeader().setDefaultAlignment(Qt.AlignLeft | Qt.AlignVCenter)
        header = self.tbl_deck_rules.horizontalHeader()
        for col, mode in enumerate([QHeaderView.ResizeToContents, QHeaderView.Stretch, QHeaderView.ResizeToContents,
                                    QHeaderView.ResizeToContents, QHeaderView.ResizeToContents, QHeaderView.Stretch,
                                    QHeaderView.Fixed]):
            header.setSectionResizeMode(col, mode)

        self.lbl_rules_empty = ui.empty_state("Todavía no hay reglas. Creá una con «Nueva regla»: por ejemplo, "
                                              "cambiar de escena cuando llega una raid.")
        panel = ui.Panel("Reglas", grow=True)
        panel.add(self.lbl_rules_empty)
        panel.add(self.tbl_deck_rules, 1)
        lay.addWidget(panel, 1)

        self.refresh_rules_table()
        return body

    def refresh_rules_table(self):
        if not hasattr(self, "tbl_deck_rules"):
            return
        rules = self.hub.settings.get("deck", {}).get("rules", [])
        self.tbl_deck_rules.setRowCount(len(rules))
        self.tbl_deck_rules.setVisible(bool(rules))
        self.lbl_rules_empty.setVisible(not rules)

        for row, r in enumerate(rules):
            cb_active = QCheckBox()
            cb_active.setChecked(bool(r.get("enabled", True)))
            cb_active.toggled.connect(lambda v, idx=row: self._toggle_rule(idx, v))
            cb_widget = QWidget()
            cb_layout = QHBoxLayout(cb_widget)
            cb_layout.addWidget(cb_active)
            cb_layout.setAlignment(Qt.AlignCenter)
            cb_layout.setContentsMargins(0, 0, 0, 0)
            self.tbl_deck_rules.setCellWidget(row, 0, cb_widget)

            min_amount = r.get("min_amount", 1)
            if isinstance(min_amount, (int, float)):
                min_amount = f"{min_amount:g}"
            self.tbl_deck_rules.setItem(row, 1, QTableWidgetItem(r.get("name", "")))
            self.tbl_deck_rules.setItem(row, 2, QTableWidgetItem(EVENT_NAMES.get(r.get("event_type", "any"), r.get("event_type", ""))))
            self.tbl_deck_rules.setItem(row, 3, QTableWidgetItem(PLATFORM_NAMES.get(r.get("platform", "any"), r.get("platform", ""))))
            self.tbl_deck_rules.setItem(row, 4, QTableWidgetItem(str(min_amount)))

            action_id = r.get("action_id", "")
            action = self.hub.deck_controller.registry.get(action_id)
            action_desc = action.name if action else action_id
            scene = (r.get("action_params") or {}).get("scene_name")
            if scene:
                action_desc += f" → {scene}"
            if r.get("revert_delay", 0) > 0:
                action_desc += f" (revierte a los {r.get('revert_delay'):g} s)"
            self.tbl_deck_rules.setItem(row, 5, QTableWidgetItem(action_desc))

            op_widget = QWidget()
            op_layout = QHBoxLayout(op_widget)
            op_layout.setContentsMargins(6, 2, 6, 2)
            op_layout.setSpacing(4)
            for btn in (
                ui.button("Editar", size="small", on_click=lambda _=False, idx=row: self.edit_rule(idx)),
                ui.button("Probar", size="small", tooltip="Probar la regla ahora",
                          on_click=lambda _=False, idx=row: self.test_rule(idx)),
                ui.button("Borrar", "danger", "small", on_click=lambda _=False, idx=row: self.delete_rule(idx)),
            ):
                op_layout.addWidget(btn)
                btn.ensurePolished()
            self.tbl_deck_rules.setCellWidget(row, 6, op_widget)
            # Las columnas con widgets no se autoajustan: el ancho se fija a mano (+ relleno de la celda)
            self.tbl_deck_rules.setColumnWidth(6, op_widget.sizeHint().width() + 14)

    def _toggle_rule(self, idx, enabled):
        rules = self.hub.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            rules[idx]["enabled"] = enabled
            self.hub.schedule_settings_save()
            self.hub.deck_controller.rule_engine.load_from_dicts(rules)

    def add_new_rule(self):
        actions = self.hub.deck_controller.registry.list_actions()
        dlg = EventRuleDialog(None, actions_list=actions, known_scenes=getattr(self, "known_scenes", []), parent=self.hub)
        if dlg.exec() == QDialog.Accepted:
            rules = self.hub.settings.setdefault("deck", {}).setdefault("rules", [])
            rules.append(dlg.rule_data)
            self.hub.schedule_settings_save()
            self.hub.deck_controller.rule_engine.load_from_dicts(rules)
            self.refresh_rules_table()
            self.append_deck_log(f"Regla '{dlg.rule_data.get('name')}' añadida", True)

    def edit_rule(self, idx):
        rules = self.hub.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            actions = self.hub.deck_controller.registry.list_actions()
            dlg = EventRuleDialog(rules[idx], actions_list=actions, known_scenes=getattr(self, "known_scenes", []), parent=self.hub)
            if dlg.exec() == QDialog.Accepted:
                rules[idx] = dlg.rule_data
                self.hub.schedule_settings_save()
                self.hub.deck_controller.rule_engine.load_from_dicts(rules)
                self.refresh_rules_table()
                self.append_deck_log(f"Regla '{dlg.rule_data.get('name')}' actualizada", True)

    def delete_rule(self, idx):
        rules = self.hub.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            r_name = rules[idx].get("name", "Regla")
            del rules[idx]
            self.hub.schedule_settings_save()
            self.hub.deck_controller.rule_engine.load_from_dicts(rules)
            self.refresh_rules_table()
            self.append_deck_log(f"Regla '{r_name}' eliminada", True)

    def test_rule(self, idx):
        rules = self.hub.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            r = rules[idx]
            test_ev = {
                "type": r.get("event_type", "sub") if r.get("event_type") != "any" else "sub",
                "platform": r.get("platform", "twitch") if r.get("platform") != "any" else "twitch",
                "amount": max(1, r.get("min_amount", 1)),
                "username": "UsuarioTest",
            }
            self.hub.deck_controller.handle_stream_event(test_ev)
