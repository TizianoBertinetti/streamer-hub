"""Herramientas Chaos Mod (GTA SA y RDR2: ronda, reglas, efectos y pantalla) y Kick Plays.

La lógica vive en chaos.py y kickplays.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

import os
import time

import chaos_rdr2
import ui_kit as ui
from chaos import (
    EVENT_ACTIONS,
    EVENT_TYPES,
    GAMES,
    META_EFFECTS,
    MOD_DRAWING_KEYS,
    MODIFIER_NAMES,
    PHASE_NAMES,
    disable_mod_kick_votes,
    read_mod_config,
    write_mod_values,
)
from chaos_levels import RARITIES, RARITY_NAMES, SEVERITIES, SEVERITY_NAMES
from kickplays import BROWSERS, PRESETS, parse_keys
from PySide6.QtCore import Qt, QTimer
from PySide6.QtGui import QIntValidator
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
    QMessageBox,
    QProgressBar,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
)

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))

CONNECTION_NOTES = {
    "sa": "El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está iniciado y el "
          "juego abierto. El puerto tiene que coincidir con Chaos.GUIWebsocketPort del archivo .toml del "
          "mod. Cerrá la KickChaosGUI: usan el mismo puerto.",
    "rdr2": "La app se conecta sola al mod (ChaosMod.asi, versión para Streamer Hub) cuando el Chaos está "
            "iniciado y el juego abierto, y el mod se prende solo: no hace falta F7. Instalalo desde la "
            "pestaña Pantalla. El puerto tiene que coincidir con «port» de ChaosMod/config.json.",
}


class GamesUI:
    """Arma las pestañas de Chaos Mod y la página de Kick Plays. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.chaos = hub.chaos
        self.kp = hub.kickplays
        self.chaos.state_changed.connect(self.refresh_chaos)
        self.chaos.log.connect(self._chaos_log)
        self.chaos.connection_changed.connect(lambda _: self.refresh_chaos())
        self.chaos.game_changed.connect(self._on_game_changed)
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
        rnd = ui.Panel("Ronda actual")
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
        self.lbl_round_rules = ui.status_text("idle", "")
        self.lbl_round_rules.setVisible(False)
        rnd.add(self.lbl_round_rules)
        rnd.add(ui.note("El chat vota escribiendo 1, 2 o 3 (un voto por persona y ronda). Gravedad, "
                        "metaefectos y eventos del stream se configuran en la pestaña Reglas."))

        # Historial
        self.list_chaos_log = ui.log_list()
        self.list_chaos_log.setMinimumHeight(160)
        hist = ui.Panel("Historial", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_chaos_log.clear)])
        hist.add(self.list_chaos_log, 1)

        # Conexión con el juego
        conn = ui.Panel("Conexión con el juego")
        self.seg_game = ui.Segmented([(g.key, g.name) for g in GAMES.values()], self.chaos.game)
        self.seg_game.changed.connect(self._choose_game)
        conn.add(self.seg_game)
        row = QHBoxLayout()
        row.addWidget(ui.field_label("Juego"))
        row.addWidget(self.hub.status_badge("chaos.game"))
        row.addStretch(1)
        conn.add(row)
        self.lbl_conn_note = conn.add(ui.note(CONNECTION_NOTES[self.chaos.game]))

        # Configuración
        conf = ui.Panel("Configuración")
        form = ui.FormGrid()
        self.sp_port = QSpinBox()
        self.sp_port.setRange(1025, 65535)
        self.sp_port.setValue(int(self.chaos.game_cfg.get("port", self.chaos.profile.default_port)))
        self.sp_port.valueChanged.connect(lambda v: (self.chaos.game_cfg.__setitem__("port", v), self._save(),
                                                     self._check_rdr2()))
        form.add_row("Puerto del mod", self.sp_port)
        form.add_row("Votación", self._spin(cfg, "interval", 10, 600, " s"))
        cb_two = QCheckBox("Dos fases: votación corta y espera entre efectos")
        cb_two.setChecked(bool(cfg.get("two_phase", False)))
        sp_window = self._spin(cfg, "vote_window", 5, 300, " s")
        sp_window.setEnabled(cb_two.isChecked())
        cb_two.toggled.connect(lambda v: (cfg.__setitem__("two_phase", v), sp_window.setEnabled(v), self._save()))
        form.add_full(cb_two)
        form.add_row("Ventana de votación", sp_window)
        self.cmb_src = cmb_src = QComboBox()
        cmb_src.addItem("La app (todas las plataformas)", "app")
        cmb_src.addItem("El mod (solo Kick, como la GUI original)", "mod")
        cmb_src.currentIndexChanged.connect(
            lambda _: (cfg.__setitem__("vote_source", cmb_src.currentData()), self._save(), self._check_mod_config()))
        form.add_row("Cuenta los votos", cmb_src)
        self._sync_vote_source()
        form.add_row("Plataformas", self._platform_checks(cfg))
        inp_reward = QLineEdit(cfg.get("rapid_fire_reward", ""))
        inp_reward.setPlaceholderText("título exacto del canje de Kick (vacío = desactivado)")
        inp_reward.editingFinished.connect(lambda: (cfg.__setitem__("rapid_fire_reward", inp_reward.text().strip()),
                                                    self._save()))
        form.add_row("Canje de fuego rápido", inp_reward)
        form.add_row("Fuego rápido dura", self._spin(cfg, "rapid_fire_seconds", 5, 120, " s"))
        conf.add(form)
        conf.add(ui.note("Los cambios de tiempos se aplican desde la próxima ronda. El overlay de OBS, la "
                         "votación en el juego y el archivo del mod están en la pestaña Pantalla."))

        lay.addLayout(ui.columns([rnd, hist], [conn, conf], stretches=[3, 2]))
        self._check_mod_config()
        self.refresh_chaos()
        return body

    def _choose_game(self, game: str):
        if self.chaos.running:
            self.seg_game.set_current(self.chaos.game)
            self._chaos_log("Detené el Chaos para cambiar de juego.", False)
            return
        if self.chaos.set_game(game):
            self._save()

    def _sync_vote_source(self):
        """En RDR2 los votos siempre los cuenta la app: el selector queda fijo en «La app»."""
        if not hasattr(self, "cmb_src"):
            return
        own_votes = self.chaos.profile.mod_votes
        self.cmb_src.blockSignals(True)
        self.cmb_src.setCurrentIndex(max(0, self.cmb_src.findData(self.chaos.vote_source)))
        self.cmb_src.blockSignals(False)
        self.cmb_src.setEnabled(own_votes)
        self.cmb_src.setToolTip("" if own_votes else "El mod de RDR2 no cuenta votos: los cuenta la app")

    def _on_game_changed(self, game: str):
        if hasattr(self, "seg_game"):
            self.seg_game.set_current(game)
            self.lbl_conn_note.setText(CONNECTION_NOTES.get(game, ""))
            self.sp_port.blockSignals(True)
            self.sp_port.setValue(int(self.chaos.game_cfg.get("port", self.chaos.profile.default_port)))
            self.sp_port.blockSignals(False)
            self._sync_vote_source()
        if hasattr(self, "panel_mod_sa"):
            self.panel_mod_sa.setVisible(game == "sa")
            self.panel_mod_rdr2.setVisible(game == "rdr2")
            self._check_rdr2()
        if hasattr(self, "tbl_fx"):
            self._fill_effects_table()
        self._chaos_log(f"Juego: {GAMES[game].name} ({len(self.chaos.effects)} efectos).", True)
        self.refresh_chaos()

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
            hidden = c.votes_hidden
            for i, (name, bar, count) in enumerate(self.vote_rows):
                if i < len(c.options) and c.phase in ("voting", "cooldown"):
                    effect = c.options[i]
                    name.setText(f"{effect.name}  ·  meta" if effect.is_meta else effect.name)
                    bar.setValue(0 if hidden else int(100 * c.votes[i] / total))
                    count.setText("? votos" if hidden else f"{c.votes[i]} voto{'s' if c.votes[i] != 1 else ''}")
                else:
                    name.setText("—")
                    bar.setValue(0)
                    count.setText("")
            self.chaos_now.set_text(c.last_effect)
            notes = []
            if running and c.modifiers:
                notes.append("Esta ronda: " + ", ".join(MODIFIER_NAMES[m] for m in sorted(c.modifiers)))
            if running and c.next_modifiers:
                notes.append("Próxima: " + ", ".join(MODIFIER_NAMES[m] for m in sorted(c.next_modifiers)))
            if running and c.pending_events:
                notes.append(f"{c.pending_events} evento{'s' if c.pending_events != 1 else ''} en cola")
            ui.set_status_text(self.lbl_round_rules, "warn", "△ " + " · ".join(notes) if notes else "")
            self.lbl_round_rules.setVisible(bool(notes))
        if hasattr(self, "seg_game"):
            self.seg_game.setEnabled(not running)
        if not running:
            self.hub.set_status("chaos.game", "idle", "Apagado")
        elif c.server.is_connected() and c.mod_info.get("enabled") is False:
            self.hub.set_status("chaos.game", "warn", "Mod apagado (F7)")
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
        info = read_mod_config(path) if path and os.path.isfile(path) else None
        self.inp_chatroom.setEnabled(info is not None)
        self.btn_mod_save.setEnabled(info is not None)
        for key, cb in self.mod_draw_checks.items():
            cb.setEnabled(info is not None and key in info["drawing"])
            cb.setChecked(bool(info and info["drawing"].get(key, False)))
        if info is not None:
            self.inp_chatroom.setText(str(info["chatroom_id"] or 0))
        if not path:
            return
        if info is None:
            ui.set_status_text(self.lbl_mod_status, "error", "No se encontró el archivo.")
            return
        port = int(self.chaos.settings.get("port", 42069))  # el .toml es de GTA SA: su puerto está arriba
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
            text = "; ".join(problems)
            ui.set_status_text(self.lbl_mod_status, "warn", "△ " + text[0].upper() + text[1:] + ".")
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
    # Pantalla: overlay de OBS y lo que dibuja el juego
    # ------------------------------------------------------------------
    def create_display_page(self):
        cfg = self.chaos.settings
        ov = cfg.setdefault("overlay", {})
        body, lay = ui.page_body()

        look = ui.Panel("Overlay para OBS")
        look.add(self.hub.obs_link("chaos"))
        form = ui.FormGrid()
        seg_style = ui.Segmented([("lacquer", "Laca"), ("paper", "Papel")], ov.get("style", "lacquer"))
        seg_style.changed.connect(lambda v: (ov.__setitem__("style", v), self._save_overlay()))
        form.add_row("Estilo", seg_style)
        cmb_pos = QComboBox()
        cmb_pos.addItem("Abajo, al centro", "bottom")
        cmb_pos.addItem("Arriba, al centro", "top")
        cmb_pos.setCurrentIndex(1 if str(ov.get("position", "bottom")).startswith("top") else 0)
        cmb_pos.currentIndexChanged.connect(
            lambda _: (ov.__setitem__("position", cmb_pos.currentData()), self._save_overlay()))
        form.add_row("Barra", cmb_pos)
        cb_fx = QCheckBox("Avisar cada efecto que sale (con su gravedad y quién lo pidió)")
        cb_fx.setChecked(bool(ov.get("show_effects", True)))
        cb_fx.toggled.connect(lambda v: (ov.__setitem__("show_effects", v), self._save_overlay()))
        form.add_full(cb_fx)
        look.add(form)
        look.add(ui.note("Fuente de navegador de pantalla completa (1920×1080). Como en el Chaos Mod "
                         "original: una barra centrada con las tres opciones, su número, gravedad y votos, y el "
                         "tiempo. Con votos ocultos no muestra los votos hasta el final. Si la votación también "
                         "se ve en el juego, la captura del juego la muestra en el stream: ponelas en lugares "
                         "distintos (el overlay abajo y la del juego arriba, por ejemplo)."))
        self.chaos_view = self.hub.make_preview_view()
        self.chaos_view.setMinimumHeight(260)
        self.hub.register_preview(self.chaos_view, "chaos")
        look.add(self.hub.preview_frame(self.chaos_view))
        look.add(ui.button_row(ui.button("Probar con una ronda de ejemplo", on_click=self._overlay_demo,
                                         tooltip="Manda una votación y un efecto de mentira al overlay")))

        game = ui.Panel("En el juego")
        cb_game = QCheckBox("Mostrar la votación en el juego")
        cb_game.setChecked(self.chaos.game_voting)
        cb_game.toggled.connect(lambda v: (self.chaos.set_game_voting(v), self._save()))
        game.add(cb_game)
        game.add(ui.note("Para verla mientras jugás. Se aplica al momento. Si la ronda tiene votos ocultos, en "
                         "el juego aparece «?%» hasta que cierra la votación. La lista de efectos activos "
                         "la dibuja siempre el mod."))

        modcfg = self.panel_mod_sa = ui.Panel("Archivo del mod")
        self.inp_mod_path = QLineEdit(cfg.get("mod_config_path", ""))
        self.inp_mod_path.setPlaceholderText("TrilogyChaosMod.SA.toml (carpeta del GTA SA)")
        self.inp_mod_path.setReadOnly(True)
        modcfg.add(ui.inline(self.inp_mod_path, ui.button("Buscar…", on_click=self._pick_mod_config),
                             spacing=6, stretch_end=False))
        self.lbl_mod_status = ui.status_text("idle", "Elegí el archivo para revisarlo y cambiarlo desde acá.")
        modcfg.add(self.lbl_mod_status)
        self.btn_mod_fix = ui.button("Que el mod no cuente votos (ChatroomId = 0)", on_click=self._fix_mod_config)
        self.btn_mod_fix.setVisible(False)
        modcfg.add(ui.button_row(self.btn_mod_fix))

        form = ui.FormGrid()
        self.inp_chatroom = QLineEdit()
        self.inp_chatroom.setValidator(QIntValidator(0, 2_000_000_000, self.inp_chatroom))
        self.inp_chatroom.setPlaceholderText("0 = el mod no se conecta a Kick")
        self.inp_chatroom.setToolTip("Número del chat de Kick (Kick.ChatroomId del .toml)")
        form.add_row("ChatroomId", ui.inline(
            self.inp_chatroom, ui.button("Usar el mío", on_click=self._use_my_chatroom,
                                         tooltip="El que encontró el MultiChat al conectarse a Kick"),
            spacing=6, stretch_end=False),
            hint="Solo hace falta si «Cuenta los votos» es «El mod». Con «La app», los votos de Kick llegan "
                 "por el MultiChat, igual que los de las otras plataformas, y acá va 0.")
        self.mod_draw_checks = {}
        for key, text in MOD_DRAWING_KEYS:
            cb = QCheckBox(text)
            self.mod_draw_checks[key] = cb
            form.add_full(cb)
        modcfg.add(form)
        self.btn_mod_save = ui.button("Guardar en el archivo", "primary", on_click=self._save_mod_values)
        modcfg.add(ui.button_row(self.btn_mod_save, align="right"))
        modcfg.add(ui.note("El juego lee el archivo al arrancar: reinicialo para ver los cambios. Si usás el "
                           "overlay, conviene apagar la barra de arriba: el overlay ya muestra el tiempo."))

        self.panel_mod_rdr2 = self._create_rdr2_panel()
        modcfg.setVisible(self.chaos.game == "sa")
        self.panel_mod_rdr2.setVisible(self.chaos.game == "rdr2")

        lay.addLayout(ui.columns([look], [game, modcfg, self.panel_mod_rdr2], stretches=[1, 1]))
        self._check_mod_config()
        self._check_rdr2()
        return body

    def _create_rdr2_panel(self):
        panel = ui.Panel("Mod de Red Dead Redemption 2")
        self.inp_rdr2_dir = QLineEdit(self.chaos.settings.get("rdr2", {}).get("game_dir", ""))
        self.inp_rdr2_dir.setPlaceholderText("Carpeta del juego (donde está RDR2.exe)")
        self.inp_rdr2_dir.setReadOnly(True)
        panel.add(ui.inline(self.inp_rdr2_dir, ui.button("Buscar…", on_click=self._pick_rdr2_dir),
                            spacing=6, stretch_end=False))
        self.lbl_rdr2_status = ui.status_text("idle", "Elegí la carpeta del juego para revisar la instalación.")
        panel.add(self.lbl_rdr2_status)
        self.cb_rdr2_timer = QCheckBox("Barra de tiempo arriba de todo")
        panel.add(self.cb_rdr2_timer)
        self.btn_rdr2_save = ui.button("Guardar en el archivo", on_click=self._save_rdr2_values)
        self.btn_rdr2_install = ui.button("Instalar el mod", "primary", on_click=self._install_rdr2)
        panel.add(ui.button_row(self.btn_rdr2_save, self.btn_rdr2_install, align="right"))
        panel.add(ui.note("Hace falta Script Hook RDR2: bajalo de dev-c.com/rdr2/scripthookrdr2 y copiá "
                          "ScriptHookRDR2.dll y dinput8.dll a la carpeta del juego."))
        panel.add(ui.note("Al instalar, el mod original queda guardado con «.original». Solo anda en el modo "
                          "historia. Usá una partida aparte: hay efectos que sacan armas, plata u honor."))
        return panel

    def _rdr2_dir(self) -> str:
        return str(self.chaos.settings.setdefault("rdr2", {}).get("game_dir", "") or "")

    def _pick_rdr2_dir(self):
        path = QFileDialog.getExistingDirectory(self.hub, "Elegí la carpeta de Red Dead Redemption 2",
                                                self._rdr2_dir())
        if path:
            self.chaos.settings.setdefault("rdr2", {})["game_dir"] = path
            self.inp_rdr2_dir.setText(path)
            self._save()
            self._check_rdr2()

    def _check_rdr2(self):
        if not hasattr(self, "lbl_rdr2_status"):
            return
        game_dir = self._rdr2_dir()
        check = chaos_rdr2.check_game_dir(game_dir)
        self.btn_rdr2_install.setEnabled(check.game_found and chaos_rdr2.has_bundle())
        self.btn_rdr2_install.setText("Actualizar el mod" if check.mod_installed else "Instalar el mod")
        self.cb_rdr2_timer.setEnabled(bool(check.config))
        self.btn_rdr2_save.setEnabled(bool(check.config))
        self.cb_rdr2_timer.setChecked(bool(check.config.get("drawTimer", True)))
        if not game_dir:
            ui.set_status_text(self.lbl_rdr2_status, "idle", "Elegí la carpeta del juego para revisar la instalación.")
            return
        port = int(self.chaos.settings.get("rdr2", {}).get("port", 9149))
        problems = check.problems(port)
        if problems:
            text = "; ".join(problems)
            ui.set_status_text(self.lbl_rdr2_status, "warn", "△ " + text[0].upper() + text[1:] + ".")
        else:
            ui.set_status_text(self.lbl_rdr2_status, "ok", "○ Script Hook y el mod están instalados y coinciden con la app.")

    def _install_rdr2(self):
        port = int(self.chaos.settings.get("rdr2", {}).get("port", 9149))
        ok, msg = chaos_rdr2.install(self._rdr2_dir(), port)
        self._chaos_log(msg + (" Abrí el juego y cargá una partida." if ok else ""), ok)
        self._check_rdr2()
        if not ok:
            ui.set_status_text(self.lbl_rdr2_status, "error", "× " + msg)

    def _save_rdr2_values(self):
        config = os.path.join(self._rdr2_dir(), chaos_rdr2.CONFIG_REL)
        if chaos_rdr2.write_config_values(config, {"drawTimer": self.cb_rdr2_timer.isChecked()}):
            self._chaos_log("Archivo del mod guardado. En el juego, apretá F7 dos veces para que lo lea.", True)
            self._check_rdr2()
        else:
            ui.set_status_text(self.lbl_rdr2_status, "error", "× No se pudo guardar el archivo.")

    def _save_overlay(self):
        self._save()
        self.hub.emit_socket("chaos_state", self.chaos.overlay_state())

    def _overlay_demo(self):
        """Ronda de mentira para ver el overlay sin el juego (no toca el estado del Chaos)."""
        if self.chaos.running:
            self._chaos_log("El Chaos está andando: el overlay ya muestra la ronda real.", False)
            return
        picks = self.chaos._pick(2, fresh=False)
        state = self.chaos.overlay_state()
        options = [{"name": e.name, "severity": self.chaos.severity_of(e.id), "meta": False, "votes": v}
                   for e, v in zip(picks, (7, 3))]
        options.insert(1, {"name": "Doble caos", "severity": "", "meta": True, "votes": 5})
        state.update(running=True, phase="voting", mode="Votación", timeLeft=18, total=30, options=options,
                     totalVotes=15, rules=["votación relámpago"], pending=1)
        self.hub.emit_socket("chaos_state", state)
        self.hub.emit_socket("chaos_effect", {"name": picks[0].name, "subtext": "Sub de @uplifto",
                                              "severity": self.chaos.severity_of(picks[0].id),
                                              "seconds": self.chaos.duration_ms(picks[0]) // 1000, "meta": False})
        QTimer.singleShot(9000, lambda: None if self.chaos.running else
                          self.hub.emit_socket("chaos_state", self.chaos.overlay_state()))

    def _use_my_chatroom(self):
        chatroom = getattr(self.hub, "kick_chatroom_id", None)
        if not chatroom:
            ui.set_status_text(self.lbl_mod_status, "warn", "△ Conectá Kick en el MultiChat y probá de nuevo.")
            return
        self.inp_chatroom.setText(str(chatroom))

    def _save_mod_values(self):
        path = self.chaos.settings.get("mod_config_path", "")
        values = {key: cb.isChecked() for key, cb in self.mod_draw_checks.items()}
        values["ChatroomId"] = int(self.inp_chatroom.text() or 0)
        if write_mod_values(path, values):
            self._chaos_log("Archivo del mod guardado. Reiniciá el juego para que lo tome.", True)
            self._check_mod_config()
            ui.set_status_text(self.lbl_mod_status, "ok", "○ Guardado. Reiniciá el juego para que lo tome.")
        else:
            ui.set_status_text(self.lbl_mod_status, "error", "× No se pudo guardar el archivo.")

    # ------------------------------------------------------------------
    # Reglas: duración por gravedad, votación, metaefectos y eventos
    # ------------------------------------------------------------------
    def create_rules_page(self):
        cfg = self.chaos.settings
        body, lay = ui.page_body()

        dur = ui.Panel("Duración por gravedad")
        form = ui.FormGrid()
        secs = cfg.setdefault("severity_seconds", {})
        hints = {"suave": "Visuales y graciosos: peatones girando, autos chiquitos, letras raras.",
                 "normal": "Cambian la forma de jugar sin ser un castigo.",
                 "fuerte": "Todos contra vos, controles bloqueados, cámara imposible.",
                 "extremo": "Lo más probable es que mueras: gravedad demente, morir de un golpe."}
        for key, name, default in SEVERITIES:
            secs.setdefault(key, default)
            sp = self._spin(secs, key, 5, 600, " s")
            sp.valueChanged.connect(lambda _: self._refresh_fx_rows())
            form.add_row(name, sp, hint=hints[key])
        dur.add(form)
        dur.add(ui.note("La gravedad de cada efecto se cambia en la pestaña Efectos. Los efectos "
                        "instantáneos (muerte, teletransportes, dinero) no usan la duración."))

        vote = ui.Panel("Votación")
        form = ui.FormGrid()
        cmb_mode = QComboBox()
        cmb_mode.addItem("Gana el más votado", "most")
        cmb_mode.addItem("Sorteo según los votos", "proportional")
        cmb_mode.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        cmb_mode.setMinimumContentsLength(12)
        cmb_mode.setCurrentIndex(max(0, cmb_mode.findData(cfg.get("vote_mode", "most"))))
        cmb_mode.currentIndexChanged.connect(
            lambda _: (cfg.__setitem__("vote_mode", cmb_mode.currentData()), self._save()))
        form.add_row("Ganador", cmb_mode,
                     hint="Proporcional: una opción con 30 % de los votos tiene 30 % de chances de ganar.")
        form.add_row("No repetir durante", self._spin(cfg, "no_repeat_rounds", 0, 20, " rondas"),
                     hint="Un efecto que estuvo en la votación no vuelve hasta pasadas esas rondas.")
        vote.add(form)
        vote.add(ui.note("La frecuencia de cada efecto (común, raro, muy raro) también se cambia en Efectos: "
                         "un efecto común sale unas 10 veces más que uno muy raro."))

        meta = ui.Panel("Metaefectos")
        form = ui.FormGrid()
        form.add_row("Aparecen en", self._spin(cfg, "meta_chance", 0, 100, " % de las rondas"))
        meta.add(form)
        disabled = cfg.setdefault("meta_disabled", [])
        for mid, name, desc in META_EFFECTS:
            cb = QCheckBox(name)
            cb.setChecked(mid not in disabled)
            cb.setToolTip(desc)
            cb.toggled.connect(lambda v, m=mid: self._toggle_meta(m, v))
            meta.add(ui.column(cb, ui.note(desc), spacing=0, stretch_end=False))
        meta.add(ui.note("Un metaefecto ocupa una de las tres opciones. Si gana, cambia las reglas de la "
                         "votación siguiente. Solo funcionan cuando la app cuenta los votos."))

        ev_cfg = cfg.setdefault("events", {})
        events = ui.Panel("Eventos del stream")
        cb_on = QCheckBox("Subs, donaciones y raids lanzan caos")
        cb_on.setChecked(bool(ev_cfg.get("enabled", True)))
        events.add(cb_on)
        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(6)
        grid.setColumnStretch(1, 1)
        grid.addWidget(ui.caption("Evento"), 0, 0)
        grid.addWidget(ui.caption("Qué pasa"), 0, 1)
        grid.addWidget(ui.caption("Mínimo"), 0, 2)
        types = ev_cfg.setdefault("types", {})
        mins_hint = {"gift": " subs", "bits": " bits", "raid": " personas", "resub": " meses"}
        rows = []
        for r, (key, name) in enumerate(EVENT_TYPES, start=1):
            rule = types.setdefault(key, {"action": "none", "min": 0})
            cmb = QComboBox()
            for akey, aname in EVENT_ACTIONS:
                cmb.addItem(aname, akey)
            cmb.setCurrentIndex(max(0, cmb.findData(rule.get("action", "none"))))
            cmb.currentIndexChanged.connect(
                lambda _, c=cmb, rl=rule: (rl.__setitem__("action", c.currentData()), self._save()))
            sp = QSpinBox()
            sp.setRange(0, 100000)
            sp.setSuffix(mins_hint.get(key, ""))
            sp.setValue(int(rule.get("min", 0) or 0))
            sp.setFixedWidth(118)
            cmb.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            cmb.setMinimumContentsLength(12)
            sp.valueChanged.connect(lambda v, rl=rule: (rl.__setitem__("min", v), self._save()))
            if key in ("follow", "sub"):
                sp.setVisible(False)
            grid.addWidget(ui.field_label(name), r, 0)
            grid.addWidget(cmb, r, 1)
            grid.addWidget(sp, r, 2)
            rows += [cmb, sp]
        events.add(grid)
        form = ui.FormGrid()
        sp_gap = self._spin(ev_cfg, "gap", 0, 120, " s")
        form.add_row("Separación", sp_gap, hint="Si llegan varios eventos juntos, se lanzan de a uno con "
                                                "esta pausa (como mucho 10 en cola).")
        events.add(form)

        def set_enabled(v):
            ev_cfg["enabled"] = v
            for w in rows + [sp_gap]:
                w.setEnabled(v)
            self._save()
        cb_on.toggled.connect(set_enabled)
        for w in rows + [sp_gap]:
            w.setEnabled(cb_on.isChecked())
        events.add(ui.note("Solo funcionan con el Chaos iniciado. «Efecto heavy» elige entre los fuertes y "
                           "extremos; el fuego rápido espera a la próxima votación. El mínimo de donación es "
                           "en la moneda en que llega. Las alertas de prueba también cuentan."))

        lay.addLayout(ui.columns([dur, vote, meta], [events], stretches=[5, 4]))
        return body

    def _toggle_meta(self, meta_id: str, enabled: bool):
        disabled = set(self.chaos.settings.get("meta_disabled") or [])
        if enabled:
            disabled.discard(meta_id)
        else:
            disabled.add(meta_id)
        self.chaos.settings["meta_disabled"] = sorted(disabled)
        self._save()

    # ------------------------------------------------------------------
    # Efectos
    # ------------------------------------------------------------------
    FX_COLS = ("Efecto", "Categoría", "Gravedad", "Duración", "Frecuencia")

    def create_effects_page(self):
        body, lay = ui.page_body(scroll=False)
        bar = QHBoxLayout()
        bar.setSpacing(8)
        self.inp_fx_search = QLineEdit()
        self.inp_fx_search.setPlaceholderText("Buscar efecto…")
        self.inp_fx_search.textChanged.connect(self._filter_effects)
        self.cmb_fx_cat = QComboBox()
        self.cmb_fx_cat.currentIndexChanged.connect(self._filter_effects)
        self.cmb_fx_sev = QComboBox()
        self.cmb_fx_sev.addItem("Toda gravedad", "")
        for key, name, _ in SEVERITIES:
            self.cmb_fx_sev.addItem(name, key)
        self.cmb_fx_sev.currentIndexChanged.connect(self._filter_effects)
        bar.addWidget(self.inp_fx_search, 2)
        bar.addWidget(self.cmb_fx_cat, 1)
        bar.addWidget(self.cmb_fx_sev, 1)
        bar.addWidget(ui.button("Habilitar visibles", on_click=lambda: self._set_visible_effects(True)))
        bar.addWidget(ui.button("Deshabilitar visibles", on_click=lambda: self._set_visible_effects(False)))
        lay.addLayout(bar)

        self.tbl_fx = QTableWidget(0, len(self.FX_COLS))
        self.tbl_fx.setHorizontalHeaderLabels(self.FX_COLS)
        self.tbl_fx.verticalHeader().setVisible(False)
        self.tbl_fx.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tbl_fx.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.tbl_fx.setEditTriggers(QAbstractItemView.NoEditTriggers)
        head = self.tbl_fx.horizontalHeader()
        head.setSectionResizeMode(0, QHeaderView.Stretch)
        for col in range(1, len(self.FX_COLS)):
            head.setSectionResizeMode(col, QHeaderView.ResizeToContents)
        self.tbl_fx.itemChanged.connect(self._effect_toggled)
        self.tbl_fx.itemSelectionChanged.connect(self._fx_selection_changed)

        # Editor de los efectos elegidos
        self.cmb_fx_set_sev = QComboBox()
        for key, name, _ in SEVERITIES:
            self.cmb_fx_set_sev.addItem(name, key)
        self.cmb_fx_set_sev.activated.connect(lambda _: self._set_selected_level(
            severity=self.cmb_fx_set_sev.currentData()))
        self.cmb_fx_set_rar = QComboBox()
        for key, name, _ in RARITIES:
            self.cmb_fx_set_rar.addItem(name, key)
        self.cmb_fx_set_rar.activated.connect(lambda _: self._set_selected_level(
            rarity=self.cmb_fx_set_rar.currentData()))
        self.btn_fx_reset = ui.button("Valores por defecto", on_click=self._reset_selected_levels,
                                      tooltip="Vuelve a la gravedad y frecuencia originales de los elegidos")
        self.lbl_fx_sel = ui.label("Elegí uno o varios efectos (Ctrl o Shift + clic).", "muted")
        editor = QHBoxLayout()
        editor.setSpacing(8)
        editor.addWidget(self.lbl_fx_sel, 1)
        editor.addWidget(ui.field_label("Gravedad"))
        editor.addWidget(self.cmb_fx_set_sev)
        editor.addWidget(ui.field_label("Frecuencia"))
        editor.addWidget(self.cmb_fx_set_rar)
        editor.addWidget(self.btn_fx_reset)

        self.lbl_fx_count = ui.label("", "muted")
        self.btn_fx_fire = ui.button("Lanzar el elegido ahora", "primary", on_click=self._fire_selected,
                                     tooltip="Manda el efecto al juego sin votación")
        panel = self.panel_fx = ui.Panel("Efectos del Chaos Mod", grow=True, actions=[self.lbl_fx_count])
        panel.add(self.tbl_fx, 1)
        panel.add(editor)
        panel.add(ui.note("Tildá los efectos que pueden salir en las votaciones. La gravedad define cuánto "
                          "dura (se ajusta en Reglas) y la frecuencia, cuántas chances tiene de salir. Los "
                          "cambios valen desde la próxima ronda."))
        panel.add(ui.button_row(self.btn_fx_fire, align="right"))
        lay.addWidget(panel, 1)
        self._fill_effects_table()
        return body

    def _fill_effects_table(self):
        """Llena la tabla con los efectos del juego elegido (se vuelve a llamar al cambiar de juego)."""
        self.panel_fx.title_label.setText(f"EFECTOS DEL CHAOS MOD · {self.chaos.profile.name.upper()}")
        self.cmb_fx_cat.blockSignals(True)
        self.cmb_fx_cat.clear()
        self.cmb_fx_cat.addItem("Todas las categorías", "")
        for cat in sorted({e.category for e in self.chaos.effects}):
            self.cmb_fx_cat.addItem(cat, cat)
        self.cmb_fx_cat.blockSignals(False)
        disabled = set(self.chaos.game_cfg.get("disabled_effects") or [])
        self.tbl_fx.blockSignals(True)
        self.tbl_fx.clearSelection()
        self.tbl_fx.setRowCount(len(self.chaos.effects))
        for row, e in enumerate(self.chaos.effects):
            item = QTableWidgetItem(e.name)
            item.setData(Qt.UserRole, e.id)
            item.setToolTip(e.id)
            item.setFlags(item.flags() | Qt.ItemIsUserCheckable)
            item.setCheckState(Qt.Unchecked if e.id in disabled else Qt.Checked)
            self.tbl_fx.setItem(row, 0, item)
            self.tbl_fx.setItem(row, 1, QTableWidgetItem(e.category))
            for col in (2, 3, 4):
                self.tbl_fx.setItem(row, col, QTableWidgetItem(""))
        self.tbl_fx.blockSignals(False)
        self._refresh_fx_rows()
        self._filter_effects()
        self._update_fx_count()

    def _fx_row_id(self, row: int) -> str:
        return self.tbl_fx.item(row, 0).data(Qt.UserRole)

    def _refresh_fx_rows(self, rows=None):
        if not hasattr(self, "tbl_fx"):
            return
        c = self.chaos
        self.tbl_fx.blockSignals(True)
        for row in (range(self.tbl_fx.rowCount()) if rows is None else rows):
            eid = self._fx_row_id(row)
            sev = c.severity_of(eid)
            overrides = c.level_override(eid)
            self.tbl_fx.item(row, 2).setText(SEVERITY_NAMES[sev] + (" *" if "severity" in overrides else ""))
            self.tbl_fx.item(row, 3).setText("al instante" if c.is_instant(eid) else f"{c.severity_seconds(sev)} s")
            self.tbl_fx.item(row, 4).setText(RARITY_NAMES[c.rarity_of(eid)] +
                                             (" *" if "rarity" in overrides else ""))
        self.tbl_fx.blockSignals(False)

    def _selected_fx_rows(self) -> list[int]:
        return sorted({i.row() for i in self.tbl_fx.selectedIndexes() if not self.tbl_fx.isRowHidden(i.row())})

    def _fx_selection_changed(self):
        rows = self._selected_fx_rows()
        for w in (self.cmb_fx_set_sev, self.cmb_fx_set_rar, self.btn_fx_reset):
            w.setEnabled(bool(rows))
        self.btn_fx_fire.setEnabled(len(rows) == 1)
        # Deshabilitado sin explicación confundía (U-18): el tooltip dice por qué
        self.btn_fx_fire.setToolTip("Manda el efecto al juego sin votación" if len(rows) == 1 else
                                    "Elegí un solo efecto en la tabla para lanzarlo" if rows else
                                    "Elegí un efecto en la tabla para lanzarlo")
        if not rows:
            self.lbl_fx_sel.setText("Elegí uno o varios efectos (Ctrl o Shift + clic).")
            return
        first = self._fx_row_id(rows[0])
        self.lbl_fx_sel.setText(self.tbl_fx.item(rows[0], 0).text() if len(rows) == 1
                                else f"{len(rows)} efectos elegidos")
        self.cmb_fx_set_sev.setCurrentIndex(self.cmb_fx_set_sev.findData(self.chaos.severity_of(first)))
        self.cmb_fx_set_rar.setCurrentIndex(self.cmb_fx_set_rar.findData(self.chaos.rarity_of(first)))

    def _set_selected_level(self, severity=None, rarity=None):
        rows = self._selected_fx_rows()
        for row in rows:
            self.chaos.set_effect_level(self._fx_row_id(row), severity=severity, rarity=rarity)
        self._refresh_fx_rows(rows)
        self._save()

    def _reset_selected_levels(self):
        rows = self._selected_fx_rows()
        for row in rows:
            self.chaos.reset_effect_levels(self._fx_row_id(row))
        self._refresh_fx_rows(rows)
        self._fx_selection_changed()
        self._save()

    def _filter_effects(self):
        text = self.inp_fx_search.text().strip().lower()
        cat = self.cmb_fx_cat.currentData() or ""
        sev = self.cmb_fx_sev.currentData() or ""
        by_id = {e.id: e for e in self.chaos.effects}
        for row in range(self.tbl_fx.rowCount()):
            e = by_id.get(self._fx_row_id(row))
            visible = ((not cat or e.category == cat) and (not sev or self.chaos.severity_of(e.id) == sev)
                       and (not text or text in e.name.lower() or text in e.id))
            self.tbl_fx.setRowHidden(row, not visible)
        self._fx_selection_changed()

    def _set_visible_effects(self, enabled: bool):
        self.tbl_fx.blockSignals(True)
        for row in range(self.tbl_fx.rowCount()):
            if not self.tbl_fx.isRowHidden(row):
                self.tbl_fx.item(row, 0).setCheckState(Qt.Checked if enabled else Qt.Unchecked)
                self.chaos.set_effect_enabled(self._fx_row_id(row), enabled)
        self.tbl_fx.blockSignals(False)
        self._save()
        self._update_fx_count()

    def _effect_toggled(self, item):
        if item.column() != 0:
            return
        self.chaos.set_effect_enabled(item.data(Qt.UserRole), item.checkState() == Qt.Checked)
        self._save()
        self._update_fx_count()

    def _update_fx_count(self):
        self.lbl_fx_count.setText(f"{len(self.chaos.enabled_effects())} de {len(self.chaos.effects)} habilitados")

    def _fire_selected(self):
        rows = self._selected_fx_rows()
        if len(rows) != 1:
            return
        effect = next((e for e in self.chaos.effects if e.id == self._fx_row_id(rows[0])), None)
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

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Chaos Mod · GTA San Andreas")
        doc.paragraph("La app reemplaza a la KickChaosGUI: el mod del juego se conecta a la app y el chat "
                      "vota cada ronda entre tres efectos.")
        doc.steps([
            "Instalá el mod (TrilogyChaosMod.SA.asi y su .toml) en la carpeta del GTA San Andreas.",
            "En **Ronda**, tocá **Iniciar Chaos** y abrí el juego: se conecta solo.",
            "El chat vota con `1`, `2` o `3`. Con *La app* cuentan los votos de Kick, TikTok, Twitch y YouTube.",
            "Para que el mod no cuente los votos de Kick por su cuenta, elegí su archivo .toml en "
            "**Pantalla → Archivo del mod** y poné `ChatroomId = 0` con el botón. Con *La app* los votos "
            "de Kick llegan por el MultiChat, así que el mod no necesita conectarse a Kick.",
            "En **Pantalla** está el **overlay para OBS** (opciones numeradas, gravedad, votos y tiempo) y "
            "el interruptor para ver o no la votación dentro del juego.",
            "En **Efectos** elegís cuáles pueden salir, su gravedad y su frecuencia, y podés lanzar uno a mano.",
        ])
        doc.note("El canje de fuego rápido (por defecto «Rapid Fire») dispara 15 segundos de efectos al azar.")
        doc.heading("Reglas")
        doc.bullets([
            "**Gravedad:** cada efecto es suave, normal, fuerte o extremo, y dura según eso (por defecto "
            "60, 45, 30 y 20 segundos). Unos peatones girando duran un minuto; que todos ataquen a CJ, "
            "medio minuto.",
            "**Frecuencia:** común, raro o muy raro. Los que matan a CJ o cortan la partida vienen como raros.",
            "**Sin repetidos:** un efecto que estuvo en la votación no vuelve hasta pasadas unas rondas.",
            "**Metaefectos:** a veces una opción cambia las reglas de la próxima votación: votos ocultos, "
            "gana el menos votado, doble caos o votación relámpago. *Triple caos* lanza tres efectos al instante.",
            "**Eventos del stream:** un sub, una donación o un raid pueden lanzar un efecto (suave, al azar "
            "o heavy) o el fuego rápido, con un mínimo por tipo.",
        ])
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_kickplays_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Kick Plays")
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
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
