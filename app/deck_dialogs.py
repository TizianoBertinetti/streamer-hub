"""Control Deck: diálogos para capturar una hotkey, configurar una tecla y armar una regla por evento."""
from __future__ import annotations

import time
from typing import Any, Dict, List, Optional

from PySide6.QtCore import (
    QTimer,
    Qt,
)
from PySide6.QtGui import QKeyEvent
from PySide6.QtWidgets import (
    QComboBox,
    QDialog,
    QDialogButtonBox,
    QDoubleSpinBox,
    QFrame,
    QGridLayout,
    QLabel,
    QLineEdit,
    QMessageBox,
    QSpinBox,
    QVBoxLayout,
)

from deck import (
    DeckAction,
    normalize_hotkey_string,
    ACTION_PARAMS,
    MAX_CHAIN,
)
import ui_kit as ui
from deck_obs_worker import (WinHotKeyFilter, OBSWorkerSignals, OBSWorker)  # noqa: F401


def _dialog_layout(dialog: QDialog) -> QVBoxLayout:
    layout = QVBoxLayout(dialog)
    layout.setContentsMargins(22, 20, 22, 18)
    layout.setSpacing(12)
    return layout


def _save_cancel_buttons(dialog: QDialog, on_save) -> QDialogButtonBox:
    box = QDialogButtonBox(QDialogButtonBox.Save | QDialogButtonBox.Cancel)
    save = box.button(QDialogButtonBox.Save)
    save.setText("Guardar")
    save.setProperty("variant", "primary")
    save.setCursor(Qt.PointingHandCursor)
    cancel = box.button(QDialogButtonBox.Cancel)
    cancel.setText("Cancelar")
    cancel.setCursor(Qt.PointingHandCursor)
    box.accepted.connect(on_save)
    box.rejected.connect(dialog.reject)
    return box


class KeyCaptureDialog(QDialog):
    """Diálogo modal para presionar la tecla o combinación deseada."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle("Capturar hotkey")
        self.setFixedSize(380, 250)
        self.captured_key: Optional[str] = None

        layout = _dialog_layout(self)
        layout.addWidget(ui.dialog_header("Capturar hotkey"))
        lbl_info = ui.label("Presioná la tecla o la combinación que querés usar (ej.: F10, Ctrl+Alt+1).",
                            "muted", wrap=True)
        layout.addWidget(lbl_info)

        self.lbl_pressed = QLabel("…")
        self.lbl_pressed.setObjectName("keyCap")
        self.lbl_pressed.setAlignment(Qt.AlignCenter)
        layout.addWidget(self.lbl_pressed, 0, Qt.AlignHCenter)

        hint = ui.label("Esc para cancelar", "note")
        hint.setAlignment(Qt.AlignCenter)
        layout.addWidget(hint)
        layout.addStretch(1)

    def keyPressEvent(self, event: QKeyEvent):
        key = event.key()
        if key == Qt.Key_Escape:
            self.reject()
            return

        mods = []
        if event.modifiers() & Qt.ControlModifier:
            mods.append("Ctrl")
        if event.modifiers() & Qt.AltModifier:
            mods.append("Alt")
        if event.modifiers() & Qt.ShiftModifier:
            mods.append("Shift")

        # Mapear tecla
        key_str = ""
        if Qt.Key_F1 <= key <= Qt.Key_F24:
            f_num = key - Qt.Key_F1 + 1
            key_str = f"F{f_num}"
        elif Qt.Key_A <= key <= Qt.Key_Z:
            key_str = chr(key)
        elif Qt.Key_0 <= key <= Qt.Key_9:
            key_str = chr(key)
        elif key == Qt.Key_Space:
            key_str = "Space"
        elif key in (Qt.Key_Return, Qt.Key_Enter):
            key_str = "Enter"
        elif key == Qt.Key_Tab:
            key_str = "Tab"
        elif key == Qt.Key_Backspace:
            key_str = "Backspace"
        elif key == Qt.Key_Delete:
            key_str = "Delete"
        elif key == Qt.Key_Insert:
            key_str = "Insert"
        elif key == Qt.Key_Home:
            key_str = "Home"
        elif key == Qt.Key_End:
            key_str = "End"
        elif key == Qt.Key_PageUp:
            key_str = "PageUp"
        elif key == Qt.Key_PageDown:
            key_str = "PageDown"

        if not key_str:
            # Solo modificador presionado por ahora
            current = "+".join(mods)
            self.lbl_pressed.setText(current if current else "…")
            return

        combo_parts = [m for m in mods if m != key_str] + [key_str]
        result = "+".join(combo_parts)
        self.captured_key = result
        self.lbl_pressed.setText(result)
        QTimer.singleShot(200, self.accept)


# ============================================================================
# 4. DIÁLOGO DE CONFIGURACIÓN DE BOTÓN DEL DECK
# ============================================================================


class DeckButtonDialog(QDialog):
    """Diálogo para configurar acción, parámetros y hotkey de un botón del Deck."""

    def __init__(
        self,
        button_data: Dict[str, Any],
        actions_list: List[DeckAction],
        all_buttons: List[Dict[str, Any]],
        known_scenes: List[str],
        known_sources_map: Dict[str, List[str]],
        known_inputs: List[str],
        parent=None,
    ):
        super().__init__(parent)
        self.setWindowTitle(f"Configurar botón #{button_data.get('id', 0) + 1}")
        self.setMinimumWidth(500)
        self.button_data = dict(button_data)
        self.actions_list = actions_list
        self.all_buttons = all_buttons
        self.known_scenes = known_scenes
        self.known_sources_map = known_sources_map
        self.known_inputs = known_inputs

        self._build_ui()
        self._load_data()

    def _build_ui(self):
        layout = _dialog_layout(self)
        layout.addWidget(ui.dialog_header(f"Configurar botón #{self.button_data.get('id', 0) + 1}"))

        layout.addLayout(self._deck_action_panel())
        layout.addWidget(self._deck_params_panel())

        layout.addLayout(self._deck_hotkey_panel())
        layout.addWidget(ui.note("Funciona aunque la app esté en segundo plano. Evitá combinaciones que ya "
                                 "use otro programa."))

        layout.addWidget(ui.label("Después, también", "fieldLabel"))
        self.setMinimumWidth(780)
        layout.addLayout(self._deck_chain_panel())
        layout.addWidget(ui.note("Por ejemplo: cambiar de escena, a los 2 s silenciar el micrófono y avisar en el "
                                 "chat. La espera de cada paso cuenta desde el anterior."))

        layout.addSpacing(4)
        layout.addWidget(ui.hrule())
        layout.addWidget(_save_cancel_buttons(self, self._on_save))

    def _deck_action_panel(self):
        form = ui.FormGrid()
        self.inp_label = QLineEdit()
        self.inp_label.setPlaceholderText("Nombre que se ve en la tecla")
        form.add_row("Etiqueta", self.inp_label)

        self.cmb_action = QComboBox()
        self.cmb_action.addItem("Sin acción", "")
        cats = {}
        for a in self.actions_list:
            cats.setdefault(a.category, []).append(a)
        for cat_name, acts in sorted(cats.items()):
            self.cmb_action.insertSeparator(self.cmb_action.count())
            for act in acts:
                suffix = "  [on/off]" if act.action_type == "toggle" else ""
                self.cmb_action.addItem(f"{act.name}{suffix}", act.id)
        self.cmb_action.currentIndexChanged.connect(self._on_action_changed)
        form.add_row("Acción", self.cmb_action)
        return form

    def _deck_params_panel(self):
        self.params_frame = QFrame()
        self.params_frame.setObjectName("subPanel")
        self.params_layout = QGridLayout(self.params_frame)
        self.params_layout.setContentsMargins(12, 10, 12, 10)
        self.params_layout.setHorizontalSpacing(14)
        self.params_layout.setVerticalSpacing(8)
        self.params_layout.setColumnStretch(1, 1)

        self.lbl_scene = ui.field_label("Escena")
        self.cmb_scene = QComboBox()
        self.cmb_scene.setEditable(True)
        self.cmb_scene.currentIndexChanged.connect(self._on_scene_changed)

        self.lbl_source = ui.field_label("Fuente")
        self.cmb_source = QComboBox()
        self.cmb_source.setEditable(True)

        self.lbl_input = ui.field_label("Entrada de audio")
        self.cmb_input = QComboBox()
        self.cmb_input.setEditable(True)

        self.lbl_text = ui.field_label("Mensaje")
        self.inp_text = QLineEdit()
        self.inp_text.setMaxLength(500)
        self.inp_text.setPlaceholderText("Lo que se escribe en el chat de Kick")
        return self.params_frame

    def _deck_hotkey_panel(self):
        hk_form = ui.FormGrid()
        self.inp_hotkey = QLineEdit()
        self.inp_hotkey.setPlaceholderText("ej.: F10, Ctrl+Alt+1")
        self.inp_hotkey.setProperty("role", "url")
        self.inp_hotkey.textChanged.connect(self._validate_hotkey)
        btn_capture = ui.button("Capturar…", on_click=self._capture_hotkey)
        btn_clear_hk = ui.button("Borrar", on_click=lambda: self.inp_hotkey.setText(""))
        hk_form.add_row("Hotkey global", ui.inline(self.inp_hotkey, btn_capture, btn_clear_hk,
                                                   spacing=6, stretch_end=False))
        self.lbl_hk_status = ui.status_text()
        hk_form.add_row("", self.lbl_hk_status)
        return hk_form

    def _deck_chain_panel(self):
        self.chain_rows = []
        chain = QGridLayout()
        chain.setHorizontalSpacing(8)
        chain.setVerticalSpacing(6)
        chain.setColumnStretch(1, 3)
        chain.setColumnStretch(2, 2)
        chain.setColumnStretch(3, 2)
        for row in range(MAX_CHAIN):
            delay = QDoubleSpinBox()
            delay.setRange(0, 600)
            delay.setDecimals(1)
            delay.setSuffix(" s")
            delay.setToolTip("Cuánto esperar antes de este paso")
            cmb = QComboBox()
            cmb.addItem("Nada más", "")
            for a in self.actions_list:
                cmb.addItem(a.name, a.id)
            fields = [QComboBox(), QComboBox()]
            for f in fields:
                f.setEditable(True)
            cmb.currentIndexChanged.connect(lambda _i, r=row: self._on_chain_action(r))
            chain.addWidget(delay, row, 0)
            chain.addWidget(cmb, row, 1)
            chain.addWidget(fields[0], row, 2)
            chain.addWidget(fields[1], row, 3)
            self.chain_rows.append((delay, cmb, fields))
        return chain

    # --- Pasos encadenados ---
    def _fill_param_field(self, field, key, value=""):
        """Deja el campo listo para el dato `key`: sus opciones conocidas y el valor guardado."""
        field.clear()
        field.addItems({"scene_name": self.known_scenes, "input_name": self.known_inputs}.get(key, []))
        field.setEditText(value)

    def _on_chain_action(self, row, params=None):
        _delay, cmb, fields = self.chain_rows[row]
        wanted = ACTION_PARAMS.get(cmb.currentData() or "", ())
        params = params or {}
        for i, field in enumerate(fields):
            field.setVisible(i < len(wanted))
            if i < len(wanted):
                key, label = wanted[i]
                self._fill_param_field(field, key, str(params.get(key, "")))
                field.lineEdit().setPlaceholderText(label)
                field.setToolTip(label)

    def _load_chain(self):
        steps = self.button_data.get("then") or []
        for row, (delay, cmb, _fields) in enumerate(self.chain_rows):
            step = steps[row] if row < len(steps) else {}
            delay.setValue(float(step.get("delay") or 0))
            cmb.blockSignals(True)
            cmb.setCurrentIndex(max(0, cmb.findData(step.get("action_id", ""))))
            cmb.blockSignals(False)
            self._on_chain_action(row, step.get("params") or {})

    def _read_chain(self):
        steps = []
        for delay, cmb, fields in self.chain_rows:
            action_id = cmb.currentData() or ""
            if not action_id:
                continue
            keys = [k for k, _label in ACTION_PARAMS.get(action_id, ())]
            params = {k: fields[i].currentText().strip() for i, k in enumerate(keys)}
            steps.append({"action_id": action_id, "params": params, "delay": round(delay.value(), 1)})
        return steps

    def _load_data(self):
        self.inp_label.setText(self.button_data.get("label", ""))
        action_id = self.button_data.get("action_id", "")

        idx = self.cmb_action.findData(action_id)
        if idx >= 0:
            self.cmb_action.setCurrentIndex(idx)
        else:
            self.cmb_action.setCurrentIndex(0)

        # Poblar escenas e inputs
        self.cmb_scene.clear()
        for s in self.known_scenes:
            self.cmb_scene.addItem(s)

        self.cmb_input.clear()
        for i in self.known_inputs:
            self.cmb_input.addItem(i)

        params = self.button_data.get("params") or {}
        if "scene_name" in params:
            self.cmb_scene.setEditText(params["scene_name"])
        if "source_name" in params:
            self.cmb_source.setEditText(params["source_name"])
        if "input_name" in params:
            self.cmb_input.setEditText(params["input_name"])
        self.inp_text.setText(params.get("text", ""))
        self._load_chain()

        self.inp_hotkey.setText(self.button_data.get("hotkey", ""))
        self._validate_hotkey(self.inp_hotkey.text())
        self._on_action_changed()

    def _on_action_changed(self):
        # Limpiar layout de parámetros
        while self.params_layout.count():
            item = self.params_layout.takeAt(0)
            w = item.widget()
            if w:
                w.setParent(None)

        act_id = self.cmb_action.currentData() or ""
        has_params = False

        if act_id == "obs.set_scene":
            self.params_layout.addWidget(self.lbl_scene, 0, 0)
            self.params_layout.addWidget(self.cmb_scene, 0, 1)
            has_params = True
        elif act_id in ("obs.toggle_source", "obs.show_source", "obs.hide_source"):
            self.params_layout.addWidget(self.lbl_scene, 0, 0)
            self.params_layout.addWidget(self.cmb_scene, 0, 1)
            self.params_layout.addWidget(self.lbl_source, 1, 0)
            self.params_layout.addWidget(self.cmb_source, 1, 1)
            self._on_scene_changed()
            has_params = True
        elif act_id in ("obs.toggle_audio_mute", "obs.mute_audio", "obs.unmute_audio"):
            self.params_layout.addWidget(self.lbl_input, 0, 0)
            self.params_layout.addWidget(self.cmb_input, 0, 1)
            has_params = True
        elif act_id == "chat.send":
            self.params_layout.addWidget(self.lbl_text, 0, 0)
            self.params_layout.addWidget(self.inp_text, 0, 1)
            has_params = True

        self.params_frame.setVisible(has_params)
        self.adjustSize()

    def _on_scene_changed(self):
        scene = self.cmb_scene.currentText().strip()
        self.cmb_source.clear()
        sources = self.known_sources_map.get(scene, [])
        for src in sources:
            self.cmb_source.addItem(src)

    def _capture_hotkey(self):
        dlg = KeyCaptureDialog(self)
        if dlg.exec() == QDialog.Accepted and dlg.captured_key:
            self.inp_hotkey.setText(dlg.captured_key)

    def _validate_hotkey(self, text: str):
        raw = text.strip()
        if not raw:
            ui.set_status_text(self.lbl_hk_status, "idle", "Sin hotkey: la tecla solo se usa con el mouse.")
            return

        try:
            canon = normalize_hotkey_string(raw)
            # Chequear duplicados
            my_id = self.button_data.get("id")
            for b in self.all_buttons:
                if b.get("id") != my_id:
                    other_hk = (b.get("hotkey") or "").strip()
                    if other_hk:
                        try:
                            if normalize_hotkey_string(other_hk) == canon:
                                ui.set_status_text(self.lbl_hk_status, "warn",
                                                   f"△ Ya está asignada al botón #{b.get('id', 0) + 1}.")
                                return
                        except ValueError:
                            pass
            ui.set_status_text(self.lbl_hk_status, "ok", f"○ Válida: {canon}")
        except ValueError as e:
            ui.set_status_text(self.lbl_hk_status, "error", f"× {e}")

    def _on_save(self):
        raw_hk = self.inp_hotkey.text().strip()
        canon_hk = ""
        if raw_hk:
            try:
                canon_hk = normalize_hotkey_string(raw_hk)
            except ValueError as e:
                QMessageBox.warning(self, "Hotkey inválida", str(e))
                return

        self.button_data["label"] = self.inp_label.text().strip()
        self.button_data["action_id"] = self.cmb_action.currentData() or ""
        self.button_data["hotkey"] = canon_hk

        params = {}
        act_id = self.button_data["action_id"]
        if act_id == "obs.set_scene":
            params["scene_name"] = self.cmb_scene.currentText().strip()
        elif act_id in ("obs.toggle_source", "obs.show_source", "obs.hide_source"):
            params["scene_name"] = self.cmb_scene.currentText().strip()
            params["source_name"] = self.cmb_source.currentText().strip()
        elif act_id in ("obs.toggle_audio_mute", "obs.mute_audio", "obs.unmute_audio"):
            params["input_name"] = self.cmb_input.currentText().strip()
        elif act_id == "chat.send":
            params["text"] = self.inp_text.text().strip()

        self.button_data["params"] = params
        self.button_data["then"] = self._read_chain()
        self.accept()


# ============================================================================
# 5. DIÁLOGO DE CONFIGURACIÓN DE REGLA DE EVENTO
# ============================================================================


class EventRuleDialog(QDialog):
    """Diálogo para agregar o editar una regla de automatización."""

    def __init__(
        self,
        rule_data: Optional[Dict[str, Any]],
        actions_list: List[DeckAction],
        known_scenes: List[str],
        parent=None,
    ):
        super().__init__(parent)
        self.setWindowTitle("Regla por evento")
        self.setMinimumWidth(480)
        self.rule_data = dict(rule_data or {})
        self.actions_list = actions_list
        self.known_scenes = known_scenes

        self._build_ui()
        self._load_data()

    def _build_ui(self):
        layout = _dialog_layout(self)
        layout.addWidget(ui.dialog_header("Regla por evento"))
        grid = ui.FormGrid()

        # Nombre
        self.inp_name = QLineEdit()
        self.inp_name.setPlaceholderText("ej.: Celebración por regalo masivo")
        grid.add_row("Nombre", self.inp_name)

        # Tipo de evento
        self.cmb_type = QComboBox()
        for tkey, tname in [
            ("any", "Cualquiera"),
            ("sub", "Suscripción (sub)"),
            ("resub", "Resuscripción (resub)"),
            ("gift", "Regalo (gift)"),
            ("bits", "Bits"),
            ("donation", "Donación (Super Chat)"),
            ("raid", "Raid"),
            ("follow", "Follow"),
            ("other", "Otro"),
        ]:
            self.cmb_type.addItem(tname, tkey)
        grid.add_row("Tipo de evento", self.cmb_type)

        # Plataforma
        self.cmb_plat = QComboBox()
        for pkey, pname in [
            ("any", "Todas las plataformas"),
            ("twitch", "Twitch"),
            ("kick", "Kick"),
            ("tiktok", "TikTok"),
            ("youtube", "YouTube"),
        ]:
            self.cmb_plat.addItem(pname, pkey)
        grid.add_row("Plataforma", self.cmb_plat)

        # Monto mínimo
        self.sp_amount = QSpinBox()
        self.sp_amount.setRange(0, 1000000)
        self.sp_amount.setValue(1)
        grid.add_row("Cantidad mínima", self.sp_amount)

        # Acción a ejecutar
        self.cmb_action = QComboBox()
        for act in self.actions_list:
            self.cmb_action.addItem(act.name, act.id)
        self.cmb_action.currentIndexChanged.connect(self._on_action_changed)
        grid.add_row("Acción", self.cmb_action)

        # Parámetro de escena si corresponde
        self.lbl_scene = ui.field_label("Escena destino")
        self.cmb_scene = QComboBox()
        self.cmb_scene.setEditable(True)
        for s in self.known_scenes:
            self.cmb_scene.addItem(s)
        grid.add_row(self.lbl_scene, self.cmb_scene)

        # Revertir tras X segundos
        self.sp_revert = QDoubleSpinBox()
        self.sp_revert.setRange(0.0, 300.0)
        self.sp_revert.setSingleStep(1.0)
        self.sp_revert.setSuffix(" s")
        self.sp_revert.setSpecialValueText("No revertir")
        grid.add_row("Revertir tras", self.sp_revert)

        layout.addLayout(grid)
        layout.addWidget(ui.note("Revertir vuelve a la escena anterior (o vuelve a ocultar la fuente) "
                                 "pasado ese tiempo."))
        layout.addSpacing(4)
        layout.addWidget(ui.hrule())
        layout.addWidget(_save_cancel_buttons(self, self._on_save))

    def _load_data(self):
        if not self.rule_data:
            self.rule_data = {"id": f"rule_{int(time.time() * 1000)}", "enabled": True}

        self.inp_name.setText(self.rule_data.get("name", "Nueva regla"))

        t_idx = self.cmb_type.findData(self.rule_data.get("event_type", "any"))
        if t_idx >= 0:
            self.cmb_type.setCurrentIndex(t_idx)

        p_idx = self.cmb_plat.findData(self.rule_data.get("platform", "any"))
        if p_idx >= 0:
            self.cmb_plat.setCurrentIndex(p_idx)

        self.sp_amount.setValue(int(self.rule_data.get("min_amount", 1)))

        act_id = self.rule_data.get("action_id", "obs.set_scene")
        a_idx = self.cmb_action.findData(act_id)
        if a_idx >= 0:
            self.cmb_action.setCurrentIndex(a_idx)

        params = self.rule_data.get("action_params") or {}
        if "scene_name" in params:
            self.cmb_scene.setEditText(params["scene_name"])

        self.sp_revert.setValue(float(self.rule_data.get("revert_delay", 0.0)))
        self._on_action_changed()

    def _on_action_changed(self):
        act_id = self.cmb_action.currentData() or ""
        is_scene = act_id == "obs.set_scene"
        self.lbl_scene.setVisible(is_scene)
        self.cmb_scene.setVisible(is_scene)

    def _on_save(self):
        name = self.inp_name.text().strip() or "Regla"
        self.rule_data["name"] = name
        self.rule_data["event_type"] = self.cmb_type.currentData()
        self.rule_data["platform"] = self.cmb_plat.currentData()
        self.rule_data["min_amount"] = self.sp_amount.value()
        self.rule_data["action_id"] = self.cmb_action.currentData()

        params = {}
        if self.rule_data["action_id"] == "obs.set_scene":
            params["scene_name"] = self.cmb_scene.currentText().strip()
        self.rule_data["action_params"] = params

        self.rule_data["revert_delay"] = self.sp_revert.value()
        self.accept()


# ============================================================================
# 6. TECLA DEL CONTROL DECK
# ============================================================================
