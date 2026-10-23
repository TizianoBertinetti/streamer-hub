"""Componentes de interfaz gráfica (PySide6) para el Control Deck.

Siguen el sistema de diseño de la app (ui_theme.py / ui_kit.py): estilo japonés de los 90,
sobrio. Las teclas del Deck se dibujan como teclas físicas de un equipo: cara, borde
inferior, leyenda con la hotkey y una luz ON/OFF para los toggles.
"""

from __future__ import annotations

import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Dict, List, Optional

from PySide6.QtCore import (
    QAbstractNativeEventFilter,
    QObject,
    QRect,
    QSize,
    QTimer,
    Qt,
    Signal,
    Slot,
)
from PySide6.QtGui import QFont, QFontMetrics, QKeyEvent, QPainter, QPen
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QDialog,
    QDialogButtonBox,
    QDoubleSpinBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QListWidget,
    QMessageBox,
    QSizePolicy,
    QSpinBox,
    QStackedWidget,
    QTableWidget,
    QTableWidgetItem,
    QToolButton,
    QVBoxLayout,
    QWidget,
)

from deck import (
    MSG,
    DeckAction,
    OBSController,
    normalize_hotkey_string,
    ACTION_PARAMS,
    DECK_PAGES,
    DECK_PER_PAGE,
    MAX_CHAIN,
)
from ui_theme import theme
import ui_kit as ui

# ============================================================================
# 1. FILTRO NATIVO PARA MENSAJES DE WINDOWS (HOTKEYS GLOBALES)
# ============================================================================


class WinHotKeyFilter(QAbstractNativeEventFilter):
    """Captura mensajes WM_HOTKEY (0x0312) desde la cola de mensajes de Windows."""

    def __init__(self, hotkey_manager):
        super().__init__()
        self.hotkey_manager = hotkey_manager

    def nativeEventFilter(self, event_type, message):
        if event_type in (b"windows_generic_MSG", "windows_generic_MSG"):
            try:
                addr = int(message)
                msg = MSG.from_address(addr)
                if msg.message == 0x0312:  # WM_HOTKEY
                    hotkey_id = int(msg.wParam)
                    self.hotkey_manager.handle_native_hotkey(hotkey_id)
                    return True, 0
            except Exception:  # noqa: BLE001, S110 - un mensaje de Windows que no es nuestro: se deja pasar
                pass
        return False, 0


# ============================================================================
# 2. WORKER DE OBS EN SEGUNDO PLANO (SIN BLOQUEAR LA GUI)
# ============================================================================


class OBSWorkerSignals(QObject):
    connection_changed = Signal(bool, str)
    data_refreshed = Signal(list, dict, list)  # scenes, sources_by_scene, inputs
    # Los intentos corren en hilos de Python sin event loop: el reintento se agenda en el hilo
    # de la interfaz con esta señal (un QTimer.singleShot desde el hilo nunca se dispararía)
    retry_requested = Signal(int)


class OBSWorker(QObject):
    """Gestiona la conexión y reconexión automática con backoff en hilo secundario."""

    HEALTH_MS = 10000   # cada cuánto se revisa que OBS siga abierto
    BACKOFF_START = 3.0  # segundos hasta el primer reintento (después crece hasta 15)

    def __init__(self, obs_controller: OBSController, get_config_cb: Callable[[], tuple[str, int, str]]):
        super().__init__()
        self.obs = obs_controller
        self.get_config = get_config_cb
        self.signals = OBSWorkerSignals()
        self.auto_reconnect = True
        self._backoff = self.BACKOFF_START
        self._timer = QTimer(self)
        self._timer.setSingleShot(True)
        self._timer.timeout.connect(self._reconnect_tick)
        self.signals.retry_requested.connect(self._timer.start)
        self._health = QTimer(self)
        self._health.setInterval(self.HEALTH_MS)
        self._health.timeout.connect(self._check_alive)
        self._is_connecting = False

    def start(self):
        self._health.start()
        self._attempt_connect()

    def connect_now(self):
        self._backoff = self.BACKOFF_START
        self.auto_reconnect = True
        self._health.start()
        self._attempt_connect()

    def disconnect_now(self):
        self.auto_reconnect = False
        self._timer.stop()
        self._health.stop()
        self.obs.disconnect()
        self.signals.connection_changed.emit(False, "Desconectado manualmente")

    def refresh_data(self):
        if not self.obs.is_connected:
            return

        def task():
            scenes = self.obs.get_scenes()
            sources_map = {}
            for s in scenes:
                sources_map[s] = self.obs.get_scene_items(s)
            inputs = self.obs.get_inputs()
            self.signals.data_refreshed.emit(scenes, sources_map, inputs)

        threading.Thread(target=task, daemon=True).start()

    def _attempt_connect(self):
        if self._is_connecting:
            return
        self._is_connecting = True

        def run():
            host, port, pwd = self.get_config()
            ok, msg = self.obs.connect(host=host, port=port, password=pwd)
            self._is_connecting = False
            self.signals.connection_changed.emit(ok, msg)
            if ok:
                self._backoff = self.BACKOFF_START
                self.refresh_data()
            else:
                self._schedule_retry()

        threading.Thread(target=run, daemon=True).start()

    def _schedule_retry(self):
        """Se puede llamar desde cualquier hilo."""
        if self.auto_reconnect:
            delay_ms = int(self._backoff * 1000)
            self._backoff = min(self._backoff * 1.5, 15.0)
            self.signals.retry_requested.emit(delay_ms)

    def _reconnect_tick(self):
        if self.auto_reconnect and not self.obs.is_connected:
            self._attempt_connect()

    def _check_alive(self):
        """Si OBS se cerró con la app abierta, marcarlo desconectado y empezar a reintentar."""
        if self._is_connecting or not self.obs.is_connected:
            return

        def run():
            if self.obs.ping():
                return
            self.obs.disconnect()
            self.signals.connection_changed.emit(False, "Se perdió la conexión con OBS")
            self._backoff = self.BACKOFF_START
            self._schedule_retry()

        threading.Thread(target=run, daemon=True).start()


# ============================================================================
# 3. DIÁLOGO PARA CAPTURAR TECLAS O COMBINACIONES
# ============================================================================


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

        form = ui.FormGrid()
        # 1. Etiqueta / Nombre
        self.inp_label = QLineEdit()
        self.inp_label.setPlaceholderText("Nombre que se ve en la tecla")
        form.add_row("Etiqueta", self.inp_label)

        # 2. Selector de Acción (agrupado por categoría)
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
        layout.addLayout(form)

        # 3. Contenedor dinámico de parámetros
        self.params_frame = QFrame()
        self.params_frame.setObjectName("subPanel")
        self.params_layout = QGridLayout(self.params_frame)
        self.params_layout.setContentsMargins(12, 10, 12, 10)
        self.params_layout.setHorizontalSpacing(14)
        self.params_layout.setVerticalSpacing(8)
        self.params_layout.setColumnStretch(1, 1)
        layout.addWidget(self.params_frame)

        # Widgets de parámetros OBS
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

        # 4. Asignación de hotkey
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
        layout.addLayout(hk_form)
        layout.addWidget(ui.note("Funciona aunque la app esté en segundo plano. Evitá combinaciones que ya "
                                 "use otro programa."))


        # 5. Pasos encadenados: más acciones que corren después de la principal
        layout.addWidget(ui.label("Después, también", "fieldLabel"))
        self.chain_rows = []
        chain = QGridLayout()
        chain.setHorizontalSpacing(8)
        chain.setVerticalSpacing(6)
        chain.setColumnStretch(1, 3)
        chain.setColumnStretch(2, 2)
        chain.setColumnStretch(3, 2)
        self.setMinimumWidth(780)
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
        layout.addLayout(chain)
        layout.addWidget(ui.note("Por ejemplo: cambiar de escena, a los 2 s silenciar el micrófono y avisar en el "
                                 "chat. La espera de cada paso cuenta desde el anterior."))

        layout.addSpacing(4)
        layout.addWidget(ui.hrule())
        layout.addWidget(_save_cancel_buttons(self, self._on_save))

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


class DeckButtonWidget(QWidget):
    """Una tecla de la botonera, dibujada como la tecla de un equipo.

    - Leyenda arriba a la izquierda con la hotkey; ⚙ arriba a la derecha para configurarla.
    - Nombre al centro; los toggles muestran una luz ON/OFF abajo.
    - La tecla de pánico ("Silenciar todo") tiene borde bermellón y se pinta entera de bermellón
      solo mientras está silenciando (en rojo todo el tiempo parecía estar siempre activa).
    """

    clicked = Signal(int)
    configure_requested = Signal(int)

    def __init__(self, button_id: int, button_data: Dict[str, Any], is_dark: bool = False, parent=None):
        super().__init__(parent)
        self.button_id = button_id
        self.button_data = button_data
        self._state: Optional[bool] = None
        self._pressed = False

        self.setMinimumSize(132, 96)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        self.setCursor(Qt.PointingHandCursor)
        self.setAttribute(Qt.WA_Hover, True)

        self.btn_gear = QToolButton(self)
        self.btn_gear.setObjectName("keyGear")
        self.btn_gear.setText("⚙")
        self.btn_gear.setFont(theme.font("symbol", 16))
        self.btn_gear.setFixedSize(22, 22)
        self.btn_gear.setCursor(Qt.PointingHandCursor)
        self.btn_gear.setToolTip("Configurar este botón")
        self.btn_gear.clicked.connect(lambda: self.configure_requested.emit(self.button_id))

        theme.changed.connect(self.update)
        self.update_view()

    def sizeHint(self) -> QSize:
        return QSize(160, 100)

    # --- Datos ---
    def _action_id(self) -> str:
        return (self.button_data.get("action_id") or "").strip()

    def _label(self) -> str:
        label = (self.button_data.get("label") or "").strip()
        if not label:
            act = self._action_id()
            label = act if act else f"Botón {self.button_id + 1}"
        return label

    def _is_panic(self) -> bool:
        return self._action_id() == "panic"

    def update_view(self, toggle_state: Optional[bool] = None):
        self._state = toggle_state
        hk = (self.button_data.get("hotkey") or "").strip()
        act = self._action_id()
        tip = [self._label(), f"Acción: {act or 'ninguna'}"]
        if hk:
            tip.append(f"Hotkey: {hk}")
        self.setToolTip("\n".join(tip))
        if bool(self.btn_gear.property("onShu")) != self._is_panic():
            self.btn_gear.setProperty("onShu", self._is_panic())
            ui.repolish(self.btn_gear)
        self.update()

    # --- Dibujo ---
    def resizeEvent(self, event):
        self.btn_gear.move(self.width() - self.btn_gear.width() - 5, 5 + (2 if self._pressed else 0))
        super().resizeEvent(event)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.TextAntialiasing, True)
        t = theme
        panic = self._is_panic() and bool(self._state)   # pánico activo: tecla entera en bermellón
        panic_key = self._is_panic()
        empty = not self._action_id()
        pressed = self._pressed
        hover = self.underMouse()

        w, h = self.width(), self.height()
        edge = 1 if pressed else 3
        top = 2 if pressed else 0
        face = QRect(0, top, w, h - top - edge)

        if panic:
            face_color = t.color("shu_press" if pressed else "shu")
            ink, ink_soft = t.color("on_shu"), t.color("on_shu")
            edge_color = t.color("shu_edge")
            border = t.color("shu_edge")
        else:
            face_color = t.color("key_press" if pressed else ("field_ro" if empty else "key_face"))
            ink = t.color("ink_3" if empty else "ink")
            ink_soft = t.color("ink_2")
            edge_color = t.color("key_edge")
            border = t.color("ink_3" if hover else "line_strong")
            if panic_key:
                border = t.color("shu")            # apagada: se reconoce como la de pánico por el borde

        p.fillRect(face, face_color)
        p.fillRect(QRect(0, h - edge, w, edge), edge_color)
        p.setPen(QPen(border, 1))
        p.setBrush(Qt.NoBrush)
        p.drawRect(QRect(0, top, w - 1, h - top - 1))

        # Leyenda de la hotkey (arriba a la izquierda)
        hk = (self.button_data.get("hotkey") or "").strip()
        if hk:
            f = t.font("mono", 11, QFont.Bold)
            p.setFont(f)
            tw = QFontMetrics(f).horizontalAdvance(hk)
            tag = QRect(8, face.top() + 8, tw + 10, 17)
            p.setPen(QPen(ink_soft if not panic else ink, 1))
            p.drawRect(tag.adjusted(0, 0, -1, -1))
            p.drawText(tag, Qt.AlignCenter, hk)

        # Luz de estado (toggles) o aviso de tecla vacía
        bottom_reserved = 0
        if self._state is not None:
            bottom_reserved = 22
            on = bool(self._state)
            led = QRect(0, 0, 16, 5)
            caption = "ACTIVO" if on else "APAGADO"
            f = t.font("ui", 10, QFont.Bold, letter_spacing=0.8)
            tw = QFontMetrics(f).horizontalAdvance(caption)
            total = led.width() + 6 + tw
            x = (w - total) // 2
            y = face.bottom() - 14
            led.moveTo(x, y)
            if panic:
                led_color = t.color("on_shu") if on else t.color("shu_edge")
            else:
                led_color = t.state_color("ok", "dot") if on else t.color("line_strong")
            p.fillRect(led, led_color)
            p.setFont(f)
            p.setPen(ink if (on or panic) else ink_soft)
            p.drawText(QRect(x + led.width() + 6, y - 6, tw + 4, 17), Qt.AlignVCenter | Qt.AlignLeft, caption)
        elif empty:
            bottom_reserved = 22
            f = t.font("ui", 10, QFont.Bold, letter_spacing=0.8)
            p.setFont(f)
            p.setPen(t.color("ink_3"))
            p.drawText(QRect(0, face.bottom() - 20, w, 16), Qt.AlignCenter, "SIN ACCIÓN")

        # Nombre
        p.setFont(t.font("ui", 13, QFont.DemiBold))
        p.setPen(ink)
        text_rect = QRect(10, face.top() + 28, w - 20, face.height() - 28 - bottom_reserved - 6)
        p.drawText(text_rect, Qt.AlignCenter | Qt.TextWordWrap, self._label())

    # --- Interacción ---
    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._pressed = True
            self.btn_gear.move(self.btn_gear.x(), 7)
            self.update()
            self.clicked.emit(self.button_id)
        elif event.button() == Qt.RightButton:
            self.configure_requested.emit(self.button_id)

    def mouseReleaseEvent(self, event):
        if self._pressed:
            self._pressed = False
            self.btn_gear.move(self.btn_gear.x(), 5)
            self.update()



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
