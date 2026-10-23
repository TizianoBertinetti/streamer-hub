"""Pestañas del Extensible: el contador, cuánto suma cada evento y cómo se ve en OBS.

La lógica vive en subathon.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

import ui_kit as ui
from PySide6.QtCore import QObject, QTimer
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMessageBox,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
)
from subathon import fmt_amount, fmt_time

POSITIONS = (("top-right", "Arriba a la derecha"), ("top-left", "Arriba a la izquierda"),
             ("bottom-right", "Abajo a la derecha"), ("bottom-left", "Abajo a la izquierda"),
             ("top", "Arriba al centro"), ("bottom", "Abajo al centro"))
STATE_BADGES = {"idle": ("idle", "Sin empezar"), "running": ("ok", "Corriendo"),
                "paused": ("warn", "En pausa"), "ended": ("idle", "Terminado")}


class SubathonUI(QObject):
    """Arma las pestañas del Extensible. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.cfg = hub.settings["subathon"]
        self.eng = hub.subathon
        self.eng.changed.connect(self._refresh)
        self.eng.log.connect(self._log)
        self._clock = QTimer(self)
        self._clock.setInterval(500)
        self._clock.timeout.connect(self._paint_time)
        self._clock.start()
        self._set_badge()

    def _save(self, resend=True):
        self.hub.schedule_settings_save()
        if resend:
            self.hub.emit_state_throttled("subathon_state", self.eng.overlay_state)

    def _spin(self, key, lo, hi, suffix, step=1, default=0):
        spin = QSpinBox()
        spin.setRange(lo, hi)
        spin.setSingleStep(step)
        spin.setSuffix(suffix)
        spin.setValue(int(self.cfg.get(key, default)))
        spin.valueChanged.connect(lambda v: (self.cfg.__setitem__(key, v), self._save(False)))
        return spin

    # ------------------------------------------------------------------
    # Panel
    # ------------------------------------------------------------------
    def create_dash_page(self):
        body, lay = ui.page_body()

        counter = ui.Panel("Contador")
        self.lbl_time = QLabel("00:00")
        self.lbl_time.setObjectName("subathonTime")
        counter.add(self.lbl_time)
        self.lbl_totals = ui.label("", "muted", wrap=True)
        counter.add(self.lbl_totals)
        self.btn_start = ui.button("Empezar", "primary", on_click=self._start)
        self.btn_pause = ui.button("Pausar", on_click=self.eng.toggle_pause)
        self.btn_reset = ui.button("Reiniciar", "danger", on_click=self._reset)   # borra el contador
        counter.add(ui.button_row(self.btn_start, self.btn_pause, self.btn_reset))
        counter.add(ui.note("«Empezar» arranca con el tiempo base y olvida los follows del extensible anterior."))

        manual = ui.Panel("Sumar o restar a mano")
        self.sp_manual = QSpinBox()
        self.sp_manual.setRange(1, 600)
        self.sp_manual.setSuffix(" min")
        self.sp_manual.setValue(5)
        manual.add(ui.inline(
            self.sp_manual,
            ui.button("Sumar", on_click=lambda: self._manual(+1)),
            ui.button("Restar", on_click=lambda: self._manual(-1)),
            spacing=8))
        manual.add(ui.note("Lo que sumás a mano no respeta el tope."))

        link = ui.Panel("Link para OBS")
        link.add(self.hub.obs_link("subathon"))
        link.add(ui.note("Fuente de navegador en OBS (1920×1080). Cómo se ve: pestaña Pantalla."))

        log = ui.Panel("Registro", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=lambda: self.log_view.clear())])
        self.log_view = ui.log_list()
        self.log_view.setMinimumHeight(200)
        log.add(self.log_view, 1)

        lay.addLayout(ui.columns([counter, manual, link], [log]))
        self._refresh()
        return body

    def _start(self):
        if self.eng.active and QMessageBox.question(
                self.hub, "Extensible",
                "Hay un extensible en curso. ¿Empezar uno nuevo desde el tiempo base?") != QMessageBox.Yes:
            return
        self.eng.start()

    def _reset(self):
        if self.eng.active and QMessageBox.question(
                self.hub, "Extensible", "¿Terminar el extensible y poner el contador en cero?") != QMessageBox.Yes:
            return
        self.eng.reset()

    def _manual(self, sign):
        if not self.eng.active:
            self._log("△ Primero tocá «Empezar».", False)
            return
        self.eng.add(sign * self.sp_manual.value() * 60, manual=True)

    def _refresh(self):
        self._set_badge()
        if not hasattr(self, "lbl_time"):
            return
        state = self.eng.state
        self.btn_start.setText("Empezar de nuevo" if state != "idle" else "Empezar")
        self.btn_pause.setText("Reanudar" if state == "paused" else "Pausar")
        self.btn_pause.setEnabled(self.eng.active)
        self.btn_reset.setEnabled(state != "idle")
        follows = len(self.eng.counted_follows)
        self.lbl_totals.setText(
            "Sin empezar: tocá «Empezar» para arrancar con el tiempo base." if state == "idle" else
            f"Sumado: {fmt_amount(self.eng.added_total)} · Follows que sumaron: {follows}")
        self.lbl_time.setProperty("state", state)
        ui.repolish(self.lbl_time)
        self._paint_time()

    def _paint_time(self):
        if hasattr(self, "lbl_time"):
            self.lbl_time.setText(fmt_time(self.eng.remaining()))

    def _set_badge(self):
        self.hub.set_status("subathon", *STATE_BADGES.get(self.eng.state, ("idle", "")))

    def _log(self, text, _ok=True):
        if hasattr(self, "log_view"):
            ui.append_log(self.log_view, text, newest_first=True)

    # ------------------------------------------------------------------
    # Tiempos
    # ------------------------------------------------------------------
    def create_times_page(self):
        body, lay = ui.page_body()

        base = ui.Panel("Tiempo base")
        form = ui.FormGrid()
        form.add_row("Arranca con", self._spin("base_minutes", 1, 10000, " min", 10, 120))
        form.add_row("Tope", self._spin("cap_minutes", 0, 100000, " min", 30, 0),
                     hint="El contador no pasa de este tiempo aunque sigan llegando eventos. 0 = sin tope.")
        base.add(form)

        events = ui.Panel("Cuánto suma cada evento")
        form = ui.FormGrid()
        form.add_row("Follow", self._spin("follow", 0, 36000, " s", 10, 30),
                     hint="Una sola vez por persona: si deja de seguir y vuelve a seguir, no suma de nuevo.")
        form.add_row("Sub o resub", self._spin("sub", 0, 36000, " s", 30, 300))
        form.add_row("Sub regalada", self._spin("gift", 0, 36000, " s", 30, 300), hint="Por cada sub regalada.")
        form.add_row("Raid", self._spin("raid", 0, 36000, " s", 30, 300))
        form.add_row("Por espectador de la raid", self._spin("raid_viewer", 0, 3600, " s", 1, 0),
                     hint="Se suma a lo de la raid: una raid de 50 con 2 s por espectador agrega 100 s más.")
        events.add(form)
        events.add(ui.note("Cuentan los eventos de Kick, Twitch, YouTube y TikTok (en TikTok los regalos son "
                           "regalos virtuales, no subs, y no suman). Solo suman con el extensible en curso."))

        rewards = ui.Panel("Canjes de puntos de Kick", grow=True, actions=[
            ui.button("Agregar", "ghost", "small", on_click=self._add_reward),
            ui.button("Quitar", "ghost", "small", on_click=self._remove_reward)])
        self.tbl_rewards = QTableWidget(0, 2)
        self.tbl_rewards.setHorizontalHeaderLabels(["Nombre del canje en Kick", "Suma"])
        self.tbl_rewards.horizontalHeader().setSectionResizeMode(0, QHeaderView.Stretch)
        self.tbl_rewards.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeToContents)
        self.tbl_rewards.verticalHeader().setVisible(False)
        self.tbl_rewards.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tbl_rewards.setMinimumHeight(160)
        rewards.add(self.tbl_rewards, 1)
        rewards.add(ui.note("Escribí el nombre del canje tal como está en Kick (no importan mayúsculas). "
                            "Cada vez que alguien lo canjea, suma ese tiempo."))
        for reward in self.cfg.get("rewards", []):
            self._reward_row(reward.get("title", ""), int(reward.get("seconds", 60)))
        self.tbl_rewards.itemChanged.connect(lambda _item: self._save_rewards())

        lay.addLayout(ui.columns([base, events], [rewards]))
        return body

    def _reward_row(self, title, seconds):
        row = self.tbl_rewards.rowCount()
        self.tbl_rewards.insertRow(row)
        self.tbl_rewards.setItem(row, 0, QTableWidgetItem(title))
        spin = QSpinBox()
        spin.setRange(1, 36000)
        spin.setSuffix(" s")
        spin.setValue(seconds)
        spin.valueChanged.connect(lambda _v: self._save_rewards())
        self.tbl_rewards.setCellWidget(row, 1, spin)
        return row

    def _add_reward(self):
        row = self._reward_row("", 60)
        self.tbl_rewards.setCurrentCell(row, 0)
        self.tbl_rewards.editItem(self.tbl_rewards.item(row, 0))

    def _remove_reward(self):
        row = self.tbl_rewards.currentRow()
        if row >= 0:
            self.tbl_rewards.removeRow(row)
            self._save_rewards()

    def _save_rewards(self):
        rewards = []
        for row in range(self.tbl_rewards.rowCount()):
            item = self.tbl_rewards.item(row, 0)
            spin = self.tbl_rewards.cellWidget(row, 1)
            title = item.text().strip() if item else ""
            if title and spin:
                rewards.append({"title": title, "seconds": spin.value()})
        self.cfg["rewards"] = rewards
        self._save(False)

    # ------------------------------------------------------------------
    # Pantalla
    # ------------------------------------------------------------------
    def create_display_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()

        look = ui.Panel("Cómo se ve")
        form = ui.FormGrid()
        inp_title = QLineEdit(cfg.get("title", "Extensible"))
        inp_title.setMaxLength(40)
        inp_title.editingFinished.connect(lambda: (cfg.__setitem__("title", inp_title.text().strip() or "Extensible"),
                                                   self._save()))
        form.add_row("Rótulo", inp_title)
        seg = ui.Segmented([("paper", "Papel"), ("lacquer", "Laca")], cfg.get("style", "paper"))
        seg.changed.connect(lambda v: (cfg.__setitem__("style", v), self._save()))
        form.add_row("Estilo", seg)
        combo = QComboBox()
        for key, text in POSITIONS:
            combo.addItem(text, key)
        combo.setCurrentIndex(max(0, combo.findData(cfg.get("position", "top-right"))))
        combo.currentIndexChanged.connect(lambda _i: (cfg.__setitem__("position", combo.currentData()), self._save()))
        form.add_row("Lugar", combo)
        chk = QCheckBox("Mostrar «+30 s» con cada evento, con quién lo sumó")
        chk.setChecked(bool(cfg.get("show_added", True)))
        chk.toggled.connect(lambda v: (cfg.__setitem__("show_added", v), self._save()))
        form.add_full(chk)
        look.add(form)
        look.add(ui.note("La vista previa (arriba a la derecha) muestra los cambios al instante."))

        link = ui.Panel("Link para OBS")
        link.add(self.hub.obs_link("subathon"))
        link.add(ui.note("Agregalo como Fuente de navegador de 1920×1080 en todas las escenas donde quieras el contador."))

        lay.addLayout(ui.columns([look], [link]))
        return body

    def create_preview_page(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Vista previa del overlay. Sumá tiempo a mano en el Panel para ver la animación.",
                               "muted", wrap=True))
        self.view = self.hub.make_preview_view()
        self.hub.register_preview(self.view, "subathon")
        lay.addWidget(self.hub.preview_frame(self.view), 1)
        return body

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.steps([
            "En **Tiempos** elegí con cuánto arranca el contador y cuánto suma cada follow, sub, sub regalada, "
            "raid y canje de puntos de Kick.",
            "En OBS: agregá una *Fuente de navegador* de 1920×1080 con el **Link para OBS**. En **Pantalla** "
            "elegís el rótulo, el estilo y el lugar.",
            "Cuando arranques el directo, tocá **Empezar**. Cada evento suma su tiempo y el overlay lo muestra.",
            "Si tenés que cortar un rato, **Pausar** congela el contador; **Reanudar** lo sigue.",
        ])
        doc.heading("Follows repetidos")
        doc.paragraph("Cada persona suma por follow una sola vez en cada extensible. Si alguien deja de seguir y "
                      "vuelve a seguir para alargar el directo, no agrega tiempo (en el registro aparece como △). "
                      "La lista se borra recién al tocar **Empezar de nuevo** o **Reiniciar**.")
        doc.heading("Bueno saber")
        doc.bullets([
            "El contador sigue el reloj de la PC: si cerrás la app sin pausar, al abrirla el tiempo siguió bajando.",
            "Con un **tope**, los eventos no lo pasan; lo que sumás a mano, sí.",
            "En TikTok los regalos son regalos virtuales, no subs: no suman como sub regalada.",
            "Desde el **Control Deck** se puede pausar o reanudar y sumar 5 minutos con una tecla.",
        ])
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
