"""Pestañas de la sección Juegos: Chaos Mod (GTA SA), lista de efectos y Kick Plays.

La lógica vive en chaos.py y kickplays.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

import os
import time

from PySide6.QtCore import Qt, QTimer
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QGridLayout,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMessageBox,
    QProgressBar,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
    QWidget,
)

import ui_kit as ui
from chaos import PHASE_NAMES, disable_mod_kick_votes, read_mod_config
from kickplays import PRESETS, parse_keys

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))


class GamesUI:
    """Arma las pestañas de Juegos. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.chaos = hub.chaos
        self.kp = hub.kickplays
        self.chaos.state_changed.connect(self.refresh_chaos)
        self.chaos.log.connect(self._chaos_log)
        self.chaos.connection_changed.connect(lambda _: self.refresh_chaos())
        self.kp.executed.connect(self._kp_executed)
        self.kp.votes_changed.connect(self._kp_votes)
        self.kp.log.connect(self._kp_log)

    # ------------------------------------------------------------------
    # Utilidades
    # ------------------------------------------------------------------
    def _save(self):
        self.hub.schedule_settings_save()

    def _platform_checks(self, cfg: dict) -> QHBoxLayout:
        checks = []
        plats = cfg.setdefault("platforms", {})
        for key, name in PLATFORMS:
            cb = QCheckBox(name)
            cb.setChecked(bool(plats.get(key, True)))
            cb.toggled.connect(lambda v, k=key: (plats.__setitem__(k, v), self._save()))
            checks.append(cb)
        return ui.inline(*checks, spacing=14)

    def _spin(self, cfg: dict, key: str, lo: int, hi: int, suffix: str) -> QSpinBox:
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int(cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: (cfg.__setitem__(key, v), self._save()))
        return sp

    # ------------------------------------------------------------------
    # Chaos Mod
    # ------------------------------------------------------------------
    def create_chaos_page(self):
        cfg = self.chaos.settings
        body, lay = ui.page_body()

        # Ronda actual
        rnd = ui.Panel("Ronda actual", "投票")
        top = QHBoxLayout()
        top.setSpacing(12)
        self.lbl_phase = ui.caption("Detenido")
        self.lbl_time = QLabel("--:--")
        self.lbl_time.setObjectName("bigTime")
        col = ui.column(self.lbl_phase, self.lbl_time, stretch_end=False, spacing=0)
        top.addLayout(col)
        top.addStretch(1)
        self.btn_chaos_start = ui.button("Iniciar Chaos", "primary", on_click=self._toggle_chaos)
        self.btn_rapid = ui.button("Fuego rápido", on_click=self.chaos.trigger_rapid_fire,
                                   tooltip="15 segundos de efectos al azar cada medio segundo")
        top.addWidget(self.btn_rapid, 0, Qt.AlignBottom)
        top.addWidget(self.btn_chaos_start, 0, Qt.AlignBottom)
        rnd.add(top)
        self.bar_time = QProgressBar()
        self.bar_time.setProperty("role", "time")
        self.bar_time.setRange(0, 1000)
        rnd.add(self.bar_time)

        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(8)
        grid.setColumnStretch(1, 1)
        self.vote_rows = []
        for i in range(3):
            num = QLabel(str(i + 1))
            num.setObjectName("voteNum")
            name = QLabel("—")
            name.setObjectName("voteName")
            bar = QProgressBar()
            bar.setRange(0, 100)
            bar.setFixedWidth(150)
            count = QLabel("0")
            count.setObjectName("voteCount")
            count.setFixedWidth(64)
            count.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
            grid.addWidget(num, i, 0)
            grid.addWidget(name, i, 1)
            grid.addWidget(bar, i, 2)
            grid.addWidget(count, i, 3)
            self.vote_rows.append((name, bar, count))
        rnd.add(grid)
        self.chaos_now = ui.NowPlaying("Último efecto", "Último efecto", "Todavía no salió ningún efecto")
        rnd.add(self.chaos_now)
        rnd.add(ui.note("El chat vota escribiendo 1, 2 o 3 (un voto por persona y ronda)."))

        # Historial
        self.list_chaos_log = ui.log_list()
        self.list_chaos_log.setMinimumHeight(160)
        hist = ui.Panel("Historial", "履歴", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_chaos_log.clear)])
        hist.add(self.list_chaos_log, 1)

        # Conexión con el juego
        conn = ui.Panel("Conexión con el juego", "接続")
        row = QHBoxLayout()
        row.addWidget(ui.field_label("Juego"))
        row.addWidget(self.hub.status_badge("chaos.game"))
        row.addStretch(1)
        conn.add(row)
        conn.add(ui.note("El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está "
                         "iniciado y el juego abierto. El puerto tiene que coincidir con "
                         "Chaos.GUIWebsocketPort del archivo .toml del mod. Cerrá la KickChaosGUI: usan el "
                         "mismo puerto."))

        # Configuración
        conf = ui.Panel("Configuración", "設定")
        form = ui.FormGrid()
        form.add_row("Puerto del mod", self._spin(cfg, "port", 1025, 65535, ""))
        form.add_row("Votación", self._spin(cfg, "interval", 10, 600, " s"))
        cb_two = QCheckBox("Dos fases: votación corta y espera entre efectos")
        cb_two.setChecked(bool(cfg.get("two_phase", False)))
        sp_window = self._spin(cfg, "vote_window", 5, 300, " s")
        sp_window.setEnabled(cb_two.isChecked())
        cb_two.toggled.connect(lambda v: (cfg.__setitem__("two_phase", v), sp_window.setEnabled(v), self._save()))
        form.add_full(cb_two)
        form.add_row("Ventana de votación", sp_window)
        form.add_row("Duración de efectos", self._spin(cfg, "effect_duration", 5, 600, " s"))
        cmb_src = QComboBox()
        cmb_src.addItem("La app (todas las plataformas)", "app")
        cmb_src.addItem("El mod (solo Kick, como la GUI original)", "mod")
        cmb_src.setCurrentIndex(max(0, cmb_src.findData(cfg.get("vote_source", "app"))))
        cmb_src.currentIndexChanged.connect(
            lambda _: (cfg.__setitem__("vote_source", cmb_src.currentData()), self._save(), self._check_mod_config()))
        form.add_row("Cuenta los votos", cmb_src)
        form.add_row("Plataformas", self._platform_checks(cfg))
        inp_reward = QLineEdit(cfg.get("rapid_fire_reward", ""))
        inp_reward.setPlaceholderText("título exacto del canje de Kick (vacío = desactivado)")
        inp_reward.editingFinished.connect(lambda: (cfg.__setitem__("rapid_fire_reward", inp_reward.text().strip()),
                                                    self._save()))
        form.add_row("Canje de fuego rápido", inp_reward)
        form.add_row("Fuego rápido dura", self._spin(cfg, "rapid_fire_seconds", 5, 120, " s"))
        conf.add(form)
        conf.add(ui.note("Los cambios de tiempos se aplican desde la próxima ronda."))

        # Archivo de config del mod
        modcfg = ui.Panel("Archivo del mod", "設定ファイル")
        self.inp_mod_path = QLineEdit(cfg.get("mod_config_path", ""))
        self.inp_mod_path.setPlaceholderText("TrilogyChaosMod.SA.toml (carpeta del GTA SA)")
        self.inp_mod_path.setReadOnly(True)
        modcfg.add(ui.inline(self.inp_mod_path, ui.button("Buscar…", on_click=self._pick_mod_config),
                             spacing=6, stretch_end=False))
        self.lbl_mod_status = ui.status_text("idle", "Opcional: sirve para revisar que el mod no cuente votos "
                                                     "por su cuenta.")
        modcfg.add(self.lbl_mod_status)
        self.btn_mod_fix = ui.button("Que el mod no cuente votos (ChatroomId = 0)", on_click=self._fix_mod_config)
        self.btn_mod_fix.setVisible(False)
        modcfg.add(ui.button_row(self.btn_mod_fix))

        lay.addLayout(ui.columns([rnd, hist], [conn, conf, modcfg], stretches=[3, 2]))
        self._check_mod_config()
        self.refresh_chaos()
        return body

    def _toggle_chaos(self):
        if self.chaos.running:
            self.chaos.stop()
        else:
            self.chaos.start()
        self.refresh_chaos()

    def refresh_chaos(self):
        c = self.chaos
        running = c.running
        if hasattr(self, "btn_chaos_start"):
            self.btn_chaos_start.setText("Detener" if running else "Iniciar Chaos")
            self.btn_chaos_start.setProperty("variant", None if running else "primary")
            ui.repolish(self.btn_chaos_start)
            self.btn_rapid.setEnabled(c.phase == "voting")
            self.lbl_phase.setText(PHASE_NAMES.get(c.phase, c.phase).upper())
            if running:
                self.lbl_time.setText(f"{max(0, c.time_left) // 60:02d}:{max(0, c.time_left) % 60:02d}")
                self.bar_time.setValue(int(1000 * max(0, c.time_left) / max(1, c.phase_total)))
            else:
                self.lbl_time.setText("--:--")
                self.bar_time.setValue(0)
            total = sum(c.votes) or 1
            for i, (name, bar, count) in enumerate(self.vote_rows):
                if i < len(c.options) and c.phase in ("voting", "cooldown"):
                    name.setText(c.options[i].name)
                    bar.setValue(int(100 * c.votes[i] / total))
                    count.setText(f"{c.votes[i]} voto{'s' if c.votes[i] != 1 else ''}")
                else:
                    name.setText("—")
                    bar.setValue(0)
                    count.setText("")
            self.chaos_now.set_text(c.last_effect)
        if not running:
            self.hub.set_status("chaos.game", "idle", "Apagado")
        elif c.server.is_connected():
            self.hub.set_status("chaos.game", "ok", "Conectado")
        else:
            self.hub.set_status("chaos.game", "warn", "Esperando al juego")

    def _chaos_log(self, msg: str, ok: bool):
        if hasattr(self, "list_chaos_log"):
            mark = ui.MARK_OK if ok else ui.MARK_ERROR
            ui.append_log(self.list_chaos_log, f"{time.strftime('%H:%M:%S')}  {mark}  {msg}",
                          limit=200, newest_first=True)

    def _pick_mod_config(self):
        path, _ = QFileDialog.getOpenFileName(self.hub, "Elegí TrilogyChaosMod.SA.toml", "",
                                              "Configuración del Chaos Mod (*.toml)")
        if path:
            self.chaos.settings["mod_config_path"] = path
            self.inp_mod_path.setText(path)
            self._save()
            self._check_mod_config()

    def _check_mod_config(self):
        if not hasattr(self, "lbl_mod_status"):
            return
        path = self.chaos.settings.get("mod_config_path", "")
        self.btn_mod_fix.setVisible(False)
        if not path:
            return
        if not os.path.isfile(path):
            ui.set_status_text(self.lbl_mod_status, "error", "No se encontró el archivo.")
            return
        info = read_mod_config(path)
        port = int(self.chaos.settings.get("port", 42069))
        problems = []
        if info["port"] is not None and info["port"] != port:
            problems.append(f"el mod usa el puerto {info['port']} y la app el {port}")
        counts_itself = bool(info["chatroom_id"])
        if counts_itself and self.chaos.settings.get("vote_source", "app") == "app":
            problems.append(f"el mod también cuenta los votos de Kick (ChatroomId = {info['chatroom_id']}), "
                            "así que se sumarían dos veces en pantalla")
            self.btn_mod_fix.setVisible(True)
        if not counts_itself and self.chaos.settings.get("vote_source") == "mod":
            problems.append("el mod no tiene ChatroomId: en modo «El mod» no va a contar votos")
        if problems:
            ui.set_status_text(self.lbl_mod_status, "warn", "△ " + "; ".join(problems).capitalize() + ".")
        else:
            ui.set_status_text(self.lbl_mod_status, "ok", "○ La configuración del mod coincide con la app.")

    def _fix_mod_config(self):
        path = self.chaos.settings.get("mod_config_path", "")
        answer = QMessageBox.question(
            self.hub, "Cambiar el archivo del mod",
            f"Se va a poner Kick.ChatroomId = 0 en:\n{path}\n\nAsí el mod deja de contar votos por su "
            "cuenta y la app cuenta los de todas las plataformas. Reiniciá el juego para que lo tome.")
        if answer == QMessageBox.Yes and disable_mod_kick_votes(path):
            self._chaos_log("ChatroomId del mod puesto en 0. Reiniciá el juego.", True)
        self._check_mod_config()

    # ------------------------------------------------------------------
    # Efectos
    # ------------------------------------------------------------------
    def create_effects_page(self):
        body, lay = ui.page_body(scroll=False)
        bar = QHBoxLayout()
        bar.setSpacing(8)
        self.inp_fx_search = QLineEdit()
        self.inp_fx_search.setPlaceholderText("Buscar efecto…")
        self.inp_fx_search.textChanged.connect(self._filter_effects)
        self.cmb_fx_cat = QComboBox()
        self.cmb_fx_cat.addItem("Todas las categorías", "")
        for cat in sorted({e.category for e in self.chaos.effects}):
            self.cmb_fx_cat.addItem(cat, cat)
        self.cmb_fx_cat.currentIndexChanged.connect(self._filter_effects)
        bar.addWidget(self.inp_fx_search, 2)
        bar.addWidget(self.cmb_fx_cat, 1)
        bar.addWidget(ui.button("Habilitar visibles", on_click=lambda: self._set_visible_effects(True)))
        bar.addWidget(ui.button("Deshabilitar visibles", on_click=lambda: self._set_visible_effects(False)))
        lay.addLayout(bar)

        self.list_fx = QListWidget()
        self.list_fx.setSelectionMode(QAbstractItemView.SingleSelection)
        disabled = set(self.chaos.settings.get("disabled_effects") or [])
        for e in self.chaos.effects:
            item = QListWidgetItem(f"{e.name}  ·  {e.category}")
            item.setData(Qt.UserRole, e.id)
            item.setToolTip(e.id)
            item.setFlags(item.flags() | Qt.ItemIsUserCheckable)
            item.setCheckState(Qt.Unchecked if e.id in disabled else Qt.Checked)
            self.list_fx.addItem(item)
        self.list_fx.itemChanged.connect(self._effect_toggled)

        self.lbl_fx_count = ui.label("", "muted")
        self.btn_fx_fire = ui.button("Lanzar el elegido ahora", "primary", on_click=self._fire_selected,
                                     tooltip="Manda el efecto al juego sin votación")
        panel = ui.Panel("Efectos del Chaos Mod", "効果一覧", grow=True, actions=[self.lbl_fx_count])
        panel.add(self.list_fx, 1)
        panel.add(ui.note("Tildá los efectos que pueden salir en las votaciones. Los cambios valen desde la "
                          "próxima ronda."))
        panel.add(ui.button_row(self.btn_fx_fire, align="right"))
        lay.addWidget(panel, 1)
        self._update_fx_count()
        return body

    def _filter_effects(self):
        text = self.inp_fx_search.text().strip().lower()
        cat = self.cmb_fx_cat.currentData() or ""
        by_id = {e.id: e for e in self.chaos.effects}
        for i in range(self.list_fx.count()):
            item = self.list_fx.item(i)
            e = by_id.get(item.data(Qt.UserRole))
            visible = (not cat or e.category == cat) and (not text or text in e.name.lower() or text in e.id)
            item.setHidden(not visible)

    def _set_visible_effects(self, enabled: bool):
        self.list_fx.blockSignals(True)
        for i in range(self.list_fx.count()):
            item = self.list_fx.item(i)
            if not item.isHidden():
                item.setCheckState(Qt.Checked if enabled else Qt.Unchecked)
                self.chaos.set_effect_enabled(item.data(Qt.UserRole), enabled)
        self.list_fx.blockSignals(False)
        self._save()
        self._update_fx_count()

    def _effect_toggled(self, item):
        self.chaos.set_effect_enabled(item.data(Qt.UserRole), item.checkState() == Qt.Checked)
        self._save()
        self._update_fx_count()

    def _update_fx_count(self):
        self.lbl_fx_count.setText(f"{len(self.chaos.enabled_effects())} de {len(self.chaos.effects)} habilitados")

    def _fire_selected(self):
        item = self.list_fx.currentItem()
        if item is None:
            return
        effect = next((e for e in self.chaos.effects if e.id == item.data(Qt.UserRole)), None)
        if effect is None:
            return
        if not self.chaos.server.is_connected():
            self._chaos_log("El juego no está conectado: iniciá el Chaos y abrí el juego.", False)
            return
        self.chaos.fire_effect(effect, "Elegido por el streamer")
        self._chaos_log(f"{effect.name} (lanzado a mano)", True)

    # ------------------------------------------------------------------
    # Kick Plays
    # ------------------------------------------------------------------
    def create_kickplays_page(self):
        cfg = self.kp.settings
        body, lay = ui.page_body()

        state = ui.Panel("Estado", "状態")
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
        self.inp_kp_window.editingFinished.connect(
            lambda: (cfg.__setitem__("window_title", self.inp_kp_window.text().strip()), self._save()))
        self.btn_kp_detect = ui.button("Detectar (3 s)", on_click=self._kp_detect,
                                       tooltip="Tocá y pasá al juego: se copia el título de la ventana activa")
        form.add_row("Ventana del juego", ui.inline(self.inp_kp_window, self.btn_kp_detect, spacing=6,
                                                     stretch_end=False))
        state.add(form)
        self.lbl_kp_window = ui.status_text("idle", "")
        state.add(self.lbl_kp_window)
        state.add(ui.note("Por seguridad, las teclas solo se mandan si la ventana activa es la del juego: "
                          "si estás en OBS o en el chat, no se escribe nada."))

        rules = ui.Panel("Reglas", "ルール")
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

        obs = ui.Panel("Link para OBS", "OBS用URL")
        obs.add(self.hub.obs_link("kickplays"))
        obs.add(ui.note("Fuente de navegador con los comandos en pantalla (sugerido 400×600)."))

        cmds = ui.Panel("Comandos", "コマンド")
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

        live = ui.Panel("En vivo", "実況", grow=True)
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

    def _kp_detect(self):
        self.btn_kp_detect.setEnabled(False)
        self.btn_kp_detect.setText("Pasá al juego…")

        def grab():
            title = self.kp.backend.foreground_title().strip()
            self.btn_kp_detect.setEnabled(True)
            self.btn_kp_detect.setText("Detectar (3 s)")
            if title and "MultiChat de Uplifto" not in title:
                self.inp_kp_window.setText(title)
                self.kp.settings["window_title"] = title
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

    # ------------------------------------------------------------------
    # Información
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Chaos Mod · GTA San Andreas", "カオス")
        doc.paragraph("La app reemplaza a la KickChaosGUI: el mod del juego se conecta a la app y el chat "
                      "vota cada ronda entre tres efectos.")
        doc.steps([
            "Instalá el mod (TrilogyChaosMod.SA.asi y su .toml) en la carpeta del GTA San Andreas.",
            "En **Chaos Mod**, tocá **Iniciar Chaos** y abrí el juego: se conecta solo.",
            "El chat vota con `1`, `2` o `3`. Con *La app* cuentan los votos de Kick, TikTok, Twitch y YouTube.",
            "Para que el mod no cuente los votos de Kick por su cuenta, elegí su archivo .toml en "
            "**Archivo del mod** y poné `ChatroomId = 0` con el botón.",
            "En **Efectos** elegís cuáles pueden salir y podés lanzar uno a mano.",
        ])
        doc.note("El canje de fuego rápido (por defecto «Rapid Fire») dispara 15 segundos de efectos al azar.")
        doc.heading("Kick Plays", "チャットで操作")
        doc.paragraph("El chat juega: cada comando del chat aprieta teclas en el juego, como Twitch Plays.")
        doc.bullets([
            "**Anarquía:** se ejecuta cada comando que llega, con un máximo por segundo y cooldown por usuario.",
            "**Democracia:** el chat vota durante unos segundos y se ejecuta el comando más votado.",
            "Elegí la **ventana del juego** (con *Detectar*): solo se mandan teclas si el juego es la ventana "
            "activa, así el chat nunca escribe en otro programa.",
            "Los presets traen comandos para GTA San Andreas, emuladores (mGBA) y juegos con WASD; "
            "la tabla se puede editar.",
            "Agregá el **Link para OBS** como fuente de navegador para mostrar los comandos en pantalla.",
        ])
        doc.note("Algunos juegos que corren como administrador no aceptan teclas de programas comunes: "
                 "en ese caso abrí la app como administrador.")
        doc.heading("Casino", "カジノ")
        doc.bullets([
            "`!slots`: tragamonedas. Tres iguales gana; tres 七 es el premio mayor.",
            "`!ruleta rojo` (negro, par, impar, verde o un número): abre una ronda; durante unos segundos "
            "se suman todos los que apuesten y después gira una vez para todos.",
            "`!bj`: una mano de blackjack contra la banca. Solo el que la empezó juega con `!pedir` y "
            "`!plantarse`; si no contesta, se planta solo.",
            "Se juega de a una partida; las demás esperan en la cola de la mesa.",
        ])
        doc.note("Es solo para divertirse: no usa los puntos del canal de ninguna plataforma.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
