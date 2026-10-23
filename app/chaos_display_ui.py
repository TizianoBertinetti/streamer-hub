"""Chaos Mod → Pantalla: cómo se ve en OBS e instalación del mod."""
from __future__ import annotations

import os

import chaos_rdr2
import ui_kit as ui
from chaos import (
    MOD_DRAWING_KEYS,
    write_mod_values,
)
from PySide6.QtCore import QTimer
from PySide6.QtGui import QIntValidator
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QFileDialog,
    QLineEdit,
)
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)


class ChaosDisplayMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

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
