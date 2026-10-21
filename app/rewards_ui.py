"""Puntos del chat → Puntos y Sorteos (y su hoja de ayuda, que también explica el Casino).

La lógica está en giveaway.py y points.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
from PySide6.QtCore import QObject, QTimer
from PySide6.QtWidgets import QCheckBox, QComboBox, QLineEdit, QListWidget, QMessageBox, QSpinBox

from giveaway import WHO
import ui_kit as ui


class RewardsUI(QObject):
    """`hub` es la ventana principal (tiene `points` y `giveaway`)."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.points = hub.points
        self.giveaway = hub.giveaway
        self.pcfg = hub.settings["points"]
        self.gcfg = hub.settings["giveaway"]
        self.giveaway.changed.connect(self._refresh_giveaway)
        self.giveaway.log.connect(lambda msg, ok: self._log(msg, ok))
        self.giveaway.winner_drawn.connect(self._on_winner)
        self.points.log.connect(lambda msg, ok: self._plog(msg, ok))
        # Los puntos cambian con cada mensaje: la lista se repinta como mucho una vez por segundo
        self._points_timer = QTimer(self)
        self._points_timer.setSingleShot(True)
        self._points_timer.setInterval(1000)
        self._points_timer.timeout.connect(self._refresh_points)
        self.points.changed.connect(lambda: self._points_timer.isActive() or self._points_timer.start())

    def _save(self):
        self.hub.schedule_settings_save()

    def _spin(self, cfg, key, lo, hi, suffix="", default=0):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int(cfg.get(key, default)))
        sp.valueChanged.connect(lambda v: (cfg.__setitem__(key, int(v)), self._save()))
        return sp

    def _check(self, cfg, key, text, default=True):
        chk = QCheckBox(text)
        chk.setChecked(bool(cfg.get(key, default)))
        chk.toggled.connect(lambda v: (cfg.__setitem__(key, bool(v)), self._save()))
        return chk

    def _line(self, cfg, key, default):
        inp = QLineEdit(str(cfg.get(key, default)))
        inp.editingFinished.connect(lambda: (cfg.__setitem__(key, inp.text().strip() or default), self._save()))
        return inp

    # ------------------------------------------------------------------
    # Sorteos
    # ------------------------------------------------------------------
    def create_giveaway_page(self):
        body, lay = ui.page_body()

        setup = ui.Panel("Sorteo")
        self.inp_prize = QLineEdit()
        self.inp_prize.setPlaceholderText("Qué se sortea (opcional)")
        self.cb_who = QComboBox()
        for key, text in WHO:
            self.cb_who.addItem(text, key)
        self.cb_who.setCurrentIndex(max(0, self.cb_who.findData(self.gcfg.get("who", "all"))))
        self.cb_who.currentIndexChanged.connect(
            lambda *_: (self.gcfg.__setitem__("who", self.cb_who.currentData()), self._save()))
        form = ui.FormGrid()
        form.add_row("Premio", self.inp_prize)
        form.add_row("Se anotan con", self._line(self.gcfg, "keyword", "!sorteo"))
        form.add_row("Pueden anotarse", self.cb_who)
        form.add_row("Chances de los subs", self._spin(self.gcfg, "sub_tickets", 1, 10, " por sub", 2),
                     hint="Con 2, un sub tiene el doble de chances que el resto.")
        form.add_row("Entrada", self._spin(self.gcfg, "cost", 0, 1000000, " puntos", 0),
                     hint="0 = gratis. Se cobra al anotarse, de los puntos del canal.")
        form.add_row("", self._check(self.gcfg, "alert", "Mostrar al ganador como alerta en OBS"))
        form.add_row("", self._check(self.gcfg, "announce", "Avisar en el chat de Kick"),
                     hint="Hace falta la cuenta conectada en MultiChat → Escribir y moderar.")
        setup.add(form)
        self.btn_open = ui.button("Abrir sorteo", "primary", on_click=self._open_giveaway)
        self.btn_close = ui.button("Cerrar inscripción", on_click=self.giveaway.close)
        self.btn_draw = ui.button("Sacar ganador", "primary", on_click=self.giveaway.draw)
        self.btn_clear = ui.button("Borrar", "ghost", on_click=self.giveaway.clear)
        setup.add(ui.button_row(self.btn_open, self.btn_close, self.btn_draw, self.btn_clear))
        self.lbl_giveaway = ui.status_text()
        self.lbl_giveaway.setWordWrap(True)
        setup.add(self.lbl_giveaway)
        setup.add(ui.note("Quien gana sale de la lista: si no contesta, «Sacar ganador» elige a otro."))

        people = ui.Panel("Anotados", grow=True)
        self.lbl_count = ui.label("", "muted")
        people.add(self.lbl_count)
        self.list_entries = QListWidget()
        self.list_entries.setMinimumHeight(200)
        people.add(self.list_entries, 1)
        self.list_glog = ui.log_list(120)
        people.add(self.list_glog)

        lay.addLayout(ui.columns([setup], [people], stretches=[1, 1]))
        self._refresh_giveaway()
        return body

    def _open_giveaway(self):
        self.giveaway.start(self.inp_prize.text())

    def _log(self, msg, ok=True):
        if hasattr(self, "list_glog"):
            ui.append_log(self.list_glog, ("○ " if ok else "") + msg, newest_first=True)

    def _on_winner(self, winner):
        if self.gcfg.get("alert", True):
            prize = self.giveaway.prize
            self.hub.emit_socket("test_stream_event", {
                "type": "other", "platform": winner["platform"] or "kick", "username": winner["name"],
                "title": "¡Ganó el sorteo!" + (f" Se lleva {prize}." if prize else "")})

    def _refresh_giveaway(self):
        if not hasattr(self, "list_entries"):
            return
        g = self.giveaway
        self.btn_open.setVisible(not g.open)
        self.btn_open.setText("Abrir otro sorteo" if g.entries or g.winners else "Abrir sorteo")
        self.btn_close.setVisible(g.open)
        self.btn_draw.setEnabled(bool(g.entries))
        self.btn_clear.setVisible(bool(g.entries or g.winners) and not g.open)
        self.list_entries.clear()
        for w in g.winners:
            self.list_entries.addItem(f"★ {w['name']} — ganó")
        for e in g.entries.values():
            extra = f" ×{e['tickets']}" if e["tickets"] > 1 else ""
            self.list_entries.addItem(f"{e['name']}{extra}")
        self.lbl_count.setText(f"{len(g.entries)} anotados · {g.total_tickets()} chances")
        if g.winners:
            ui.set_status_text(self.lbl_giveaway, "ok", f"○ Ganó {g.winners[-1]['name']}.")
        elif g.open:
            ui.set_status_text(self.lbl_giveaway, "ok", f"Abierto: se anotan escribiendo «{g.keyword}».")
        else:
            ui.set_status_text(self.lbl_giveaway, "idle", "Inscripción cerrada." if g.entries else "")

    # ------------------------------------------------------------------
    # Puntos
    # ------------------------------------------------------------------
    def create_points_page(self):
        body, lay = ui.page_body()

        earn = ui.Panel("Cómo se ganan")
        form = ui.FormGrid()
        form.add_row("", self._check(self.pcfg, "enabled", "Puntos del canal activados"))
        form.add_row("Se llaman", self._line(self.pcfg, "name", "puntos"))
        form.add_row("Por chatear", self._spin(self.pcfg, "per_message", 0, 10000, " puntos", 10))
        form.add_row("Cada", self._spin(self.pcfg, "cooldown", 5, 3600, " s", 60),
                     hint="Escribir más seguido no suma más: así no conviene llenar el chat de mensajes.")
        form.add_row("Por seguir", self._spin(self.pcfg, "follow", 0, 1000000, " puntos", 50))
        form.add_row("Por suscribirse", self._spin(self.pcfg, "sub", 0, 1000000, " puntos", 500))
        form.add_row("Por cada sub regalada", self._spin(self.pcfg, "gift", 0, 1000000, " puntos", 300))
        form.add_row("Por una raid", self._spin(self.pcfg, "raid", 0, 1000000, " puntos", 200))
        form.add_row("Por acertar una predicción", self._spin(self.pcfg, "prediction", 0, 1000000, " puntos", 200))
        earn.add(form)

        use = ui.Panel("Cómo se usan")
        form = ui.FormGrid()
        form.add_row("Jugar al casino cuesta", self._spin(self.pcfg, "casino_cost", 0, 1000000, " puntos", 0),
                     hint="0 = gratis, como hasta ahora.")
        form.add_row("Ganar en el casino da", self._spin(self.pcfg, "casino_win", 0, 1000000, " puntos", 100))
        form.add_row("Ver el saldo", self._line(self.pcfg, "command", "!puntos"))
        form.add_row("Darle a otro", self._line(self.pcfg, "give_command", "!dar"),
                     hint="!dar usuario cantidad")
        form.add_row("", self._check(self.pcfg, "announce", "Contestar en el chat de Kick"),
                     hint="Hace falta la cuenta conectada en MultiChat → Escribir y moderar. Sin ella los puntos "
                          "se cuentan igual, pero el saldo solo se ve acá.")
        use.add(form)
        use.add(ui.note("La entrada de los sorteos también se puede cobrar en puntos (pestaña Sorteos)."))

        board = ui.Panel("Saldos", grow=True, actions=[
            ui.button("Poner todo en cero", "ghost", "small", on_click=self._reset_points),
        ])
        self.inp_user = QLineEdit()
        self.inp_user.setPlaceholderText("usuario")
        self.sp_amount = QSpinBox()
        self.sp_amount.setRange(-1000000, 1000000)
        self.sp_amount.setValue(100)
        board.add(ui.inline(self.inp_user, self.sp_amount, ui.button("Sumar", on_click=self._grant),
                            stretch_end=False))
        self.lbl_points = ui.status_text()
        board.add(self.lbl_points)
        self.list_points = QListWidget()
        self.list_points.setMinimumHeight(260)
        board.add(self.list_points, 1)
        self.list_plog = ui.log_list(100)
        board.add(self.list_plog)

        lay.addLayout(ui.columns([earn, use], [board], stretches=[1, 1]))
        self._refresh_points()
        return body

    def _plog(self, msg, ok=True):
        if hasattr(self, "list_plog"):
            ui.append_log(self.list_plog, ("○ " if ok else "") + msg, newest_first=True)

    def _refresh_points(self):
        if not hasattr(self, "list_points"):
            return
        self.list_points.clear()
        for i, (name, n) in enumerate(self.points.top(50), 1):
            self.list_points.addItem(f"{i}. {name} — {n:,}".replace(",", "."))
        if not self.list_points.count():
            self.list_points.addItem("Todavía nadie tiene puntos.")

    def _grant(self):
        user, amount = self.inp_user.text().strip().lstrip("@"), self.sp_amount.value()
        if not user or not amount:
            return
        key = self.points.find(user)
        platform = key.partition(":")[0] if key else "kick"
        total = self.points.add(platform, user, amount)
        ui.set_status_text(self.lbl_points, "ok", f"○ {user} ahora tiene {total} {self.points.unit}.")

    def _reset_points(self):
        answer = QMessageBox.question(self.hub, "Puntos", "¿Poner en cero los puntos de todos? No se puede deshacer.")
        if answer == QMessageBox.Yes:
            self.points.reset()
            self._refresh_points()

    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Puntos del canal")
        doc.paragraph("Puntos propios de la app: el chat los gana participando y los gasta en el casino y en los "
                      "sorteos. Son independientes de los puntos de Kick y de las otras plataformas.")
        doc.bullets([
            "En **Puntos → Cómo se ganan** elegí cuántos da cada mensaje (con espera entre uno y otro), un follow, "
            "una sub, una sub regalada, una raid o acertar una predicción.",
            "Desde el chat: `!puntos` muestra el saldo y `!dar` le pasa puntos a otro (los comandos se pueden cambiar).",
            "La tabla **Saldos** muestra quién tiene más; se guarda sola y entra en la copia de seguridad.",
        ])
        doc.heading("Sorteos")
        doc.bullets([
            "Escribí el premio y abrí el sorteo: el chat se anota con la palabra elegida (por defecto `!sorteo`).",
            "Podés limitarlo a subs, darles más chances a los subs y cobrar la entrada en puntos.",
            "«Sacar ganador» elige a uno de los anotados; si no contesta, volvé a sacar.",
        ])
        doc.heading("Casino")
        doc.bullets([
            "`!slots`: tragamonedas. Tres iguales gana; tres 7 es el premio mayor.",
            "`!ruleta rojo` (negro, par, impar, verde o un número): abre una ronda; durante unos segundos "
            "se suman todos los que apuesten y después gira una vez para todos.",
            "`!bj`: una mano de blackjack contra la banca. Solo el que la empezó juega con `!pedir` y "
            "`!plantarse`; si no contesta, se planta solo.",
            "Se juega de a una partida; las demás esperan en la cola de la mesa.",
        ])
        doc.note("No usa los puntos del canal de Kick ni de otra plataforma. Si querés, jugar puede costar "
                 "puntos de la app y ganar puede darlos (pestaña Puntos).")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
