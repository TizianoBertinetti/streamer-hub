"""Kick Plays: el chat aprieta teclas en el juego."""
from __future__ import annotations

import time

import ui_kit as ui
from kickplays import BROWSERS, PRESETS, parse_keys
from PySide6.QtCore import Qt, QTimer
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QHBoxLayout,
    QHeaderView,
    QLineEdit,
    QTableWidget,
    QTableWidgetItem,
)
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)


class KickPlaysMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Kick Plays
    # ------------------------------------------------------------------
    def create_kickplays_page(self):
        cfg = self.kp.settings
        body, lay = ui.page_body()

        state = ui.Panel("Estado")
        self.cb_kp_enabled = QCheckBox("Kick Plays activo: el chat manda teclas al juego")
        self.cb_kp_enabled.setChecked(self.kp.enabled)
        self.cb_kp_enabled.toggled.connect(self._kp_toggle)
        state.add(self.cb_kp_enabled)
        form = ui.FormGrid()
        mode = ui.Segmented([("anarchy", "Anarquía"), ("democracy", "Democracia")], current=cfg.get("mode", "anarchy"))
        mode.changed.connect(lambda m: (self.kp.set_mode(m), self._save(), self._kp_push_state()))
        form.add_row("Modo", ui.inline(mode))
        self.inp_kp_window = QLineEdit(cfg.get("window_title", ""))
        self.inp_kp_window.setPlaceholderText("parte del título, ej.: GTA: San Andreas")
        self.inp_kp_window.editingFinished.connect(self._kp_window_edited)
        self.btn_kp_detect = ui.button("Detectar (3 s)", on_click=self._kp_detect,
                                       tooltip="Tocá y pasá al juego: se copia el título de la ventana activa")
        form.add_row("Ventana del juego", ui.inline(self.inp_kp_window, self.btn_kp_detect, spacing=6,
                                                     stretch_end=False))
        state.add(form)
        self.lbl_kp_window = ui.status_text("idle", "")
        state.add(self.lbl_kp_window)
        state.add(ui.note("Por seguridad, las teclas solo se mandan si la ventana activa es la del juego: "
                          "si estás en OBS o en el chat, no se escribe nada."))

        rules = ui.Panel("Reglas")
        rform = ui.FormGrid()
        inp_prefix = QLineEdit(cfg.get("prefix", ""))
        inp_prefix.setPlaceholderText("vacío = el comando solo, ej.: arriba")
        inp_prefix.editingFinished.connect(lambda: (cfg.__setitem__("prefix", inp_prefix.text().strip()), self._save()))
        rform.add_row("Prefijo", inp_prefix)
        rform.add_row("Cooldown por usuario", self._spin(cfg, "user_cooldown", 0, 60, " s"))
        rform.add_row("Máximo por segundo", self._spin(cfg, "max_per_second", 1, 20, " comandos"))
        rform.add_row("Votación (democracia)", self._spin(cfg, "vote_seconds", 2, 60, " s"))
        rform.add_row("Plataformas", self._platform_checks(cfg))
        rules.add(rform)

        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("kickplays"))
        obs.add(ui.note("Fuente de navegador con los comandos en pantalla (sugerido 400×600)."))

        cmds = ui.Panel("Comandos")
        prow = QHBoxLayout()
        self.cmb_kp_preset = QComboBox()
        for name in PRESETS:
            self.cmb_kp_preset.addItem(name, name)
        self.cmb_kp_preset.setCurrentIndex(max(0, self.cmb_kp_preset.findData(cfg.get("preset", ""))))
        prow.addWidget(ui.field_label("Preset"))
        prow.addWidget(self.cmb_kp_preset, 1)
        prow.addWidget(ui.button("Cargar", on_click=self._kp_load_preset))
        cmds.add(prow)
        self.tbl_kp = QTableWidget(0, 3)
        self.tbl_kp.setHorizontalHeaderLabels(["Comando del chat", "Teclas", "Duración (ms)"])
        self.tbl_kp.verticalHeader().setVisible(False)
        self.tbl_kp.setShowGrid(False)
        self.tbl_kp.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tbl_kp.horizontalHeader().setDefaultAlignment(Qt.AlignLeft | Qt.AlignVCenter)
        self.tbl_kp.horizontalHeader().setSectionResizeMode(QHeaderView.Stretch)
        self.tbl_kp.setMinimumHeight(260)
        self.tbl_kp.itemChanged.connect(self._kp_table_changed)
        cmds.add(self.tbl_kp)
        cmds.add(ui.button_row(ui.button("Agregar comando", on_click=self._kp_add_row),
                               ui.button("Quitar", "danger", on_click=self._kp_remove_row)))
        self.lbl_kp_cmds = ui.status_text("idle", "")
        cmds.add(self.lbl_kp_cmds)
        cmds.add(ui.note("Teclas: letras, números, SPACE, ENTER, SHIFT, CTRL, ALT, UP/DOWN/LEFT/RIGHT, F1–F12, "
                         "NUM0–NUM9. Varias juntas con +, ej.: W+SPACE."))

        live = ui.Panel("En vivo", grow=True)
        self.kp_now = ui.NowPlaying("Último comando", "Último comando", "Todavía no hubo comandos")
        live.add(self.kp_now)
        self.lbl_kp_votes = ui.label("", "muted", wrap=True)
        live.add(self.lbl_kp_votes)
        self.list_kp_log = ui.log_list()
        self.list_kp_log.setMinimumHeight(140)
        live.add(self.list_kp_log, 1)

        lay.addLayout(ui.columns([state, rules, obs], [cmds, live]))
        self._kp_fill_table()
        self._kp_update_window_status()
        self._kp_window_timer = QTimer(self.tbl_kp)
        self._kp_window_timer.setInterval(2000)
        self._kp_window_timer.timeout.connect(self._kp_update_window_status)
        self._kp_window_timer.start()
        return body

    def _kp_toggle(self, value: bool):
        if value and not self.kp.settings.get("window_title"):
            self.cb_kp_enabled.blockSignals(True)
            self.cb_kp_enabled.setChecked(False)
            self.cb_kp_enabled.blockSignals(False)
            ui.set_status_text(self.lbl_kp_window, "warn", "△ Primero elegí la ventana del juego.")
            return
        self.kp.set_enabled(value)
        self._save()
        self._kp_push_state()
        self.hub.update_deck_grid_states()

    def sync_enabled(self):
        """Cuando el Deck cambia el estado de Kick Plays."""
        if hasattr(self, "cb_kp_enabled"):
            self.cb_kp_enabled.blockSignals(True)
            self.cb_kp_enabled.setChecked(self.kp.enabled)
            self.cb_kp_enabled.blockSignals(False)
        self._kp_push_state()

    def _kp_window_edited(self):
        title = self.inp_kp_window.text().strip()
        if title != self.kp.settings.get("window_title", ""):
            # Escrito a mano: el ejecutable que se había detectado puede ser de otro juego
            self.kp.settings["window_title"] = title
            self.kp.settings["window_process"] = ""
            self._save()

    def _kp_detect(self):
        self.btn_kp_detect.setEnabled(False)
        self.btn_kp_detect.setText("Pasá al juego…")

        def grab():
            title = self.kp.backend.foreground_title().strip()
            process = self.kp.backend.foreground_process()
            self.btn_kp_detect.setEnabled(True)
            self.btn_kp_detect.setText("Detectar (3 s)")
            if process in BROWSERS:
                ui.set_status_text(self.lbl_kp_window, "warn", "△ Eso es un navegador: Kick Plays no le manda teclas.")
                return
            if title and self.hub.windowTitle() not in title:
                self.inp_kp_window.setText(title)
                self.kp.settings["window_title"] = title
                self.kp.settings["window_process"] = process
                self._save()
            self._kp_update_window_status()

        QTimer.singleShot(3000, self.btn_kp_detect, grab)

    def _kp_update_window_status(self):
        target = self.kp.settings.get("window_title", "")
        if not target:
            ui.set_status_text(self.lbl_kp_window, "idle", "Sin ventana elegida: no se manda ninguna tecla.")
        elif self.kp.window_ok():
            ui.set_status_text(self.lbl_kp_window, "ok", "○ El juego es la ventana activa.")
        else:
            ui.set_status_text(self.lbl_kp_window, "idle", "El juego no es la ventana activa ahora.")

    def _kp_fill_table(self):
        self.tbl_kp.blockSignals(True)
        commands = self.kp.settings.get("commands") or []
        self.tbl_kp.setRowCount(len(commands))
        for row, c in enumerate(commands):
            self.tbl_kp.setItem(row, 0, QTableWidgetItem(str(c.get("command", ""))))
            self.tbl_kp.setItem(row, 1, QTableWidgetItem(str(c.get("keys", ""))))
            self.tbl_kp.setItem(row, 2, QTableWidgetItem(str(c.get("hold_ms", 150))))
        self.tbl_kp.blockSignals(False)
        self._kp_validate()

    def _kp_table_changed(self, _item=None):
        commands = []
        for row in range(self.tbl_kp.rowCount()):
            cells = [self.tbl_kp.item(row, col) for col in range(3)]
            texts = [c.text().strip() if c else "" for c in cells]
            try:
                hold = int(texts[2])
            except ValueError:
                hold = 150
            commands.append({"command": texts[0].lower(), "keys": texts[1].upper(), "hold_ms": hold})
        self.kp.settings["commands"] = commands
        self._save()
        self._kp_validate()

    def _kp_validate(self):
        errors = []
        seen = set()
        for c in self.kp.settings.get("commands") or []:
            name = c.get("command", "")
            if not name:
                continue
            if name in seen:
                errors.append(f"«{name}» está repetido")
            seen.add(name)
            try:
                parse_keys(c.get("keys", ""))
            except ValueError as e:
                errors.append(f"«{name}»: {e}")
        if errors:
            ui.set_status_text(self.lbl_kp_cmds, "error", "× " + "; ".join(errors[:3]))
        else:
            ui.set_status_text(self.lbl_kp_cmds, "ok", f"○ {len(seen)} comandos listos.")

    def _kp_add_row(self):
        self.tbl_kp.blockSignals(True)
        row = self.tbl_kp.rowCount()
        self.tbl_kp.insertRow(row)
        for col, text in enumerate(("nuevo", "W", "200")):
            self.tbl_kp.setItem(row, col, QTableWidgetItem(text))
        self.tbl_kp.blockSignals(False)
        self._kp_table_changed()
        self.tbl_kp.editItem(self.tbl_kp.item(row, 0))

    def _kp_remove_row(self):
        row = self.tbl_kp.currentRow()
        if row >= 0:
            self.tbl_kp.removeRow(row)
            self._kp_table_changed()

    def _kp_load_preset(self):
        name = self.cmb_kp_preset.currentData()
        self.kp.settings["preset"] = name
        self.kp.settings["commands"] = [dict(c) for c in PRESETS[name]]
        self._save()
        self._kp_fill_table()

    def _kp_executed(self, ev: dict):
        votes = ev.get("votes")
        who = f"{votes} votos" if votes else f"@{ev.get('user')}"
        text = f"{ev.get('command', '').upper()}  ·  {who}  →  {ev.get('keys', '')}"
        if hasattr(self, "kp_now"):
            self.kp_now.set_text(text)
            ui.append_log(self.list_kp_log, f"{time.strftime('%H:%M:%S')}  {ui.MARK_OK}  {text}",
                          limit=200, newest_first=True)
        self.hub.emit_socket("kickplays_event", ev)

    def _kp_votes(self, data: dict):
        if hasattr(self, "lbl_kp_votes"):
            votes = data.get("votes") or {}
            if self.kp.settings.get("mode") == "democracy" and self.kp.enabled:
                ranking = ", ".join(f"{k} ({v})" for k, v in sorted(votes.items(), key=lambda kv: -kv[1])[:5])
                self.lbl_kp_votes.setText(f"Votación: {ranking or 'sin votos'} · se ejecuta en {data.get('left', 0)} s")
            else:
                self.lbl_kp_votes.setText("")
        self._kp_push_state(data)

    def _kp_push_state(self, data: dict | None = None):
        data = data or {"votes": {}, "left": 0}
        self.hub.emit_socket("kickplays_state", {
            "enabled": self.kp.enabled, "mode": self.kp.settings.get("mode", "anarchy"),
            "votes": data.get("votes", {}), "left": data.get("left", 0)})

    def _kp_log(self, msg: str, ok: bool):
        if hasattr(self, "list_kp_log"):
            mark = ui.MARK_OK if ok else ui.MARK_WARN
            ui.append_log(self.list_kp_log, f"{time.strftime('%H:%M:%S')}  {mark}  {msg}",
                          limit=200, newest_first=True)
