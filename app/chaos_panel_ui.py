"""Chaos Mod → Panel: arrancar, votaciones y estado del mod."""
from __future__ import annotations

import os
import time

import ui_kit as ui
from chaos import (
    GAMES,
    MODIFIER_NAMES,
    PHASE_NAMES,
    disable_mod_kick_votes,
    read_mod_config,
)
from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QFileDialog,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QMessageBox,
    QProgressBar,
    QSpinBox,
)
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)


class ChaosPanelMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Chaos Mod
    # ------------------------------------------------------------------
    def create_chaos_page(self):
        cfg = self.chaos.settings
        body, lay = ui.page_body()
        rnd = self._chaos_round_panel()
        hist = self._chaos_history_panel()
        conn = self._chaos_connection_panel()
        conf = self._chaos_config_panel(cfg)

        lay.addLayout(ui.columns([rnd, hist], [conn, conf], stretches=[3, 2]))
        self._check_mod_config()
        self.refresh_chaos()
        return body

    def _chaos_round_panel(self):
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
        return rnd

    def _chaos_history_panel(self):
        self.list_chaos_log = ui.log_list()
        self.list_chaos_log.setMinimumHeight(160)
        hist = ui.Panel("Historial", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_chaos_log.clear)])
        hist.add(self.list_chaos_log, 1)
        return hist

    def _chaos_connection_panel(self):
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
        return conn

    def _chaos_config_panel(self, cfg):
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
        return conf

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
