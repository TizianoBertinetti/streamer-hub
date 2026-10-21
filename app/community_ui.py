"""Herramienta Votaciones y metas: encuestas, predicciones, metas y rankings del chat.

La lógica vive en community.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

from PySide6.QtCore import QRectF, Qt, Signal
from PySide6.QtGui import QPainter, QPen
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QComboBox, QGridLayout, QLineEdit, QListWidget, QListWidgetItem, QSpinBox,
    QWidget,
)

import ui_kit as ui
from community import (
    BOARDS, DEFAULT_LAYOUT, ELEMENTS, GOAL_KIND_NAMES, GOAL_KINDS, POLL_MAX_OPTIONS, POSITIONS, PRED_MAX_OPTIONS,
    layout_of,
)
from ui_theme import theme

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))
PAGES = (("/", "Encuesta y predicción"), ("/goals.html", "Metas"), ("/leaderboard.html", "Ranking"),
         ("/all.html", "Todo junto"))
POSITION_NAMES = {"top-left": "arriba a la izquierda", "top": "arriba al centro", "top-right": "arriba a la derecha",
                  "left": "a la izquierda", "center": "al centro", "right": "a la derecha",
                  "bottom-left": "abajo a la izquierda", "bottom": "abajo al centro",
                  "bottom-right": "abajo a la derecha"}


class PositionGrid(QWidget):
    """Una pantalla en miniatura partida en 9 zonas: se hace clic en la zona donde va el elemento."""

    changed = Signal(str)

    def __init__(self, pos="top", parent=None):
        super().__init__(parent)
        self.pos = pos
        self.setFixedSize(66, 40)
        self.setCursor(Qt.PointingHandCursor)
        self.setToolTip(POSITION_NAMES.get(pos, ""))
        theme.changed.connect(lambda *_: self.update())

    def set_pos(self, pos):
        self.pos = pos
        self.setToolTip(POSITION_NAMES.get(pos, ""))
        self.update()

    def _cell(self, index) -> QRectF:
        w, h = (self.width() - 2) / 3, (self.height() - 2) / 3
        return QRectF(1 + (index % 3) * w, 1 + (index // 3) * h, w, h)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.fillRect(self.rect(), theme.color("field"))
        for i, pos in enumerate(POSITIONS):
            cell = self._cell(i).adjusted(2, 2, -2, -2)
            p.fillRect(cell, theme.color("shu") if pos == self.pos else theme.color("line"))
        p.setPen(QPen(theme.color("line_strong"), 1))
        p.drawRect(self.rect().adjusted(0, 0, -1, -1))

    def mousePressEvent(self, event):
        for i, pos in enumerate(POSITIONS):
            if self._cell(i).contains(event.position()):
                if pos != self.pos:
                    self.set_pos(pos)
                    self.changed.emit(pos)
                return


class CommunityUI:
    """Arma las pestañas de Votaciones y metas. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.community = hub.community
        self.cfg = self.community.settings
        self.community.state_changed.connect(self._refresh)
        self.community.log.connect(self._log)

    def _save(self, resend=False):
        self.hub.schedule_settings_save()
        if resend:
            self.hub.emit_socket("community_state", self.community.overlay_state())

    # ------------------------------------------------------------------
    # Votaciones: encuesta y predicción
    # ------------------------------------------------------------------
    def _option_inputs(self, count, placeholder):
        """Campos de opciones: los primeros dos siempre, el resto opcionales."""
        inputs = []
        for i in range(count):
            inp = QLineEdit()
            inp.setPlaceholderText(f"{placeholder} {i + 1}" + ("" if i < 2 else " (opcional)"))
            inputs.append(inp)
        return inputs

    def create_votes_page(self):
        body, lay = ui.page_body()

        # Encuesta
        poll = ui.Panel("Encuesta")
        self.poll_status = ui.NowPlaying("Sin encuesta", "Encuesta", "No hay ninguna abierta")
        poll.add(self.poll_status)
        self.inp_poll_q = QLineEdit()
        self.inp_poll_q.setPlaceholderText("Pregunta")
        self.poll_opts = self._option_inputs(POLL_MAX_OPTIONS, "Opción")
        self.sp_poll_secs = QSpinBox()
        self.sp_poll_secs.setRange(10, 3600)
        self.sp_poll_secs.setSuffix(" s")
        self.sp_poll_secs.setValue(int(self.cfg["poll"].get("seconds", 60)))
        self.sp_poll_secs.valueChanged.connect(lambda v: (self.cfg["poll"].__setitem__("seconds", v), self._save()))
        form = ui.FormGrid()
        form.add_row("Pregunta", self.inp_poll_q)
        for inp in self.poll_opts:
            form.add_full(inp)
        form.add_row("Dura", self.sp_poll_secs)
        poll.add(form)
        self.lbl_poll = ui.status_text()
        poll.add(ui.button_row(
            ui.button("Abrir encuesta", "primary", on_click=self._start_poll),
            ui.button("Cerrar ahora", on_click=self.community.close_poll),
            ui.button("Cancelar", "danger", on_click=self.community.cancel_poll),
        ))
        poll.add(self.lbl_poll)
        poll.add(ui.note("El chat vota con el número. Un mod puede abrirla desde el chat: "
                         "«!encuesta ¿Qué jugamos? | Opción A | Opción B»."))

        # Predicción
        pred = ui.Panel("Predicción")
        self.pred_status = ui.NowPlaying("Sin predicción", "Predicción", "No hay ninguna abierta")
        pred.add(self.pred_status)
        self.inp_pred_q = QLineEdit()
        self.inp_pred_q.setPlaceholderText("¿Qué va a pasar?")
        self.pred_opts = self._option_inputs(PRED_MAX_OPTIONS, "Resultado")
        self.sp_pred_secs = QSpinBox()
        self.sp_pred_secs.setRange(10, 3600)
        self.sp_pred_secs.setSuffix(" s")
        self.sp_pred_secs.setValue(int(self.cfg["prediction"].get("seconds", 90)))
        self.sp_pred_secs.valueChanged.connect(
            lambda v: (self.cfg["prediction"].__setitem__("seconds", v), self._save()))
        form = ui.FormGrid()
        form.add_row("Pregunta", self.inp_pred_q)
        for inp in self.pred_opts:
            form.add_full(inp)
        form.add_row("Se cierra a los", self.sp_pred_secs)
        pred.add(form)
        self.lbl_pred = ui.status_text()
        pred.add(ui.button_row(
            ui.button("Abrir predicción", "primary", on_click=self._start_prediction),
            ui.button("Cerrar votos", on_click=self.community.lock_prediction),
            ui.button("Cancelar", "danger", on_click=self.community.cancel_prediction),
        ))
        pred.add(ui.label("Cuando termine, marcá qué pasó:", "muted"))
        self.pred_result_row = ui.button_row()
        self.pred_result_buttons = []
        for i in range(PRED_MAX_OPTIONS):
            btn = ui.button(f"Ganó {i + 1}", on_click=lambda _=False, n=i: self._resolve(n))
            self.pred_result_buttons.append(btn)
            self.pred_result_row.addWidget(btn)
        pred.add(self.pred_result_row)
        pred.add(ui.note("Quien acierta suma en el ranking de «Videntes». Un mod puede manejarla desde el chat: "
                         "«!prediccion ¿Gana? | Sí | No», «!prediccion cerrar» y «!prediccion ganador 1»."))

        # Actividad
        self.list_log = ui.log_list(150)
        log = ui.Panel("Actividad", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)

        lay.addLayout(ui.columns([poll, pred], [log], stretches=[1, 1]))
        self._refresh()
        return body

    @staticmethod
    def _filled(inputs):
        return [t for t in (w.text().strip() for w in inputs) if t]

    def _start_poll(self):
        question = self.inp_poll_q.text().strip()
        options = self._filled(self.poll_opts)
        if not question or len(options) < 2:
            ui.set_status_text(self.lbl_poll, "error", "Escribí la pregunta y al menos dos opciones.")
            return
        if not self.community.start_poll(question, options):
            ui.set_status_text(self.lbl_poll, "error", "Ya hay una encuesta abierta: cerrala o cancelala antes.")
            return
        ui.set_status_text(self.lbl_poll, "ok", "Encuesta abierta.")

    def _start_prediction(self):
        question = self.inp_pred_q.text().strip()
        options = self._filled(self.pred_opts)
        if not question or len(options) < 2:
            ui.set_status_text(self.lbl_pred, "error", "Escribí la pregunta y al menos dos resultados.")
            return
        if not self.community.start_prediction(question, options):
            ui.set_status_text(self.lbl_pred, "error", "Ya hay una predicción en curso: resolvela o cancelala.")
            return
        ui.set_status_text(self.lbl_pred, "ok", "Predicción abierta.")

    def _resolve(self, index):
        hits = self.community.resolve_prediction(index)
        if hits < 0:
            ui.set_status_text(self.lbl_pred, "error", "No hay una predicción para resolver.")
        else:
            ui.set_status_text(self.lbl_pred, "ok", f"Resultado marcado: acertaron {hits}.")

    def _refresh(self):
        if not hasattr(self, "poll_status"):
            return
        poll = self.community.poll_view()
        if not poll:
            self.poll_status.set_text("")
        else:
            lead = max(poll["options"], key=lambda o: o["votes"])
            state = f"Abierta, quedan {poll['left']} s" if poll["state"] == "open" else "Cerrada"
            self.poll_status.set_text(f"{poll['question']} · {state} · {poll['totalVotes']} votos"
                                      + (f" · va ganando {lead['name']}" if poll["totalVotes"] else ""))
        pred = self.community.prediction_view()
        if not pred:
            self.pred_status.set_text("")
            count = 0
        else:
            names = {"open": f"Abierta, quedan {pred['left']} s", "locked": "Votos cerrados",
                     "resolved": "Resuelta"}
            self.pred_status.set_text(f"{pred['question']} · {names[pred['state']]} · {pred['totalVotes']} votos")
            count = len(pred["options"])
        for i, btn in enumerate(self.pred_result_buttons):
            btn.setVisible(i < count)
            if i < count:
                btn.setText(f"Ganó: {pred['options'][i]['name']}"[:34])
                btn.setEnabled(pred["state"] in ("open", "locked"))

    def _log(self, line, ok=True):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line, limit=300)

    # ------------------------------------------------------------------
    # Metas
    # ------------------------------------------------------------------
    def create_goals_page(self):
        body, lay = ui.page_body()

        new = ui.Panel("Nueva meta")
        self.inp_goal_label = QLineEdit()
        self.inp_goal_label.setPlaceholderText("Ej.: 500 seguidores")
        self.cmb_goal_kind = QComboBox()
        for key, name in GOAL_KINDS:
            self.cmb_goal_kind.addItem(name, key)
        self.sp_goal_target = QSpinBox()
        self.sp_goal_target.setRange(1, 10_000_000)
        self.sp_goal_target.setValue(100)
        form = ui.FormGrid()
        form.add_row("Nombre", self.inp_goal_label)
        form.add_row("Cuenta", self.cmb_goal_kind)
        form.add_row("Objetivo", self.sp_goal_target)
        new.add(form)
        self.lbl_goal = ui.status_text()
        new.add(ui.button_row(ui.button("Agregar meta", "primary", on_click=self._add_goal)))
        new.add(self.lbl_goal)
        new.add(ui.note("La meta cuenta desde que la creás, no el total del canal: una de follows suma uno por cada "
                        "follow nuevo. «A mano» no avanza sola; usá los botones +1 y +10."))

        self.list_goals = QListWidget()
        self.list_goals.setMinimumHeight(190)
        self.list_goals.setSelectionMode(QAbstractItemView.SingleSelection)
        self.list_goals.currentRowChanged.connect(lambda _: self._sync_goal_buttons())
        goals = ui.Panel("Metas activas")
        goals.add(self.list_goals)
        self.btn_goal_buttons = [
            ui.button("+1", size="small", on_click=lambda: self._bump_goal(1)),
            ui.button("+10", size="small", on_click=lambda: self._bump_goal(10)),
            ui.button("−1", size="small", on_click=lambda: self._bump_goal(-1)),
            ui.button("Reiniciar", size="small", on_click=self._reset_goal),
            ui.button("Borrar", "danger", "small", on_click=self._remove_goal),
        ]
        goals.add(ui.button_row(*self.btn_goal_buttons))

        lay.addLayout(ui.columns([new], [goals], stretches=[1, 1]))
        self._refresh_goals()
        self.community.state_changed.connect(self._refresh_goals)
        return body

    def _add_goal(self):
        goal = self.community.add_goal(self.inp_goal_label.text(), self.cmb_goal_kind.currentData(),
                                       self.sp_goal_target.value())
        if not goal:
            ui.set_status_text(self.lbl_goal, "error", "Poné un nombre y un objetivo mayor a cero.")
            return
        self.inp_goal_label.clear()
        ui.set_status_text(self.lbl_goal, "ok", f"Meta creada: {goal['label']}.")
        self._save()

    def _selected_goal(self):
        item = self.list_goals.currentItem()
        return item.data(Qt.UserRole) if item else None

    def _bump_goal(self, amount):
        gid = self._selected_goal()
        if gid:
            self.community.add_to_goal(gid, amount)
            self._save()

    def _reset_goal(self):
        gid = self._selected_goal()
        if gid:
            self.community.reset_goal(gid)
            self._save()

    def _remove_goal(self):
        gid = self._selected_goal()
        if gid:
            self.community.remove_goal(gid)
            self._save()

    def _sync_goal_buttons(self):
        on = self._selected_goal() is not None
        for btn in self.btn_goal_buttons:
            btn.setEnabled(on)

    def _refresh_goals(self):
        if not hasattr(self, "list_goals"):
            return
        selected = self._selected_goal()
        self.list_goals.blockSignals(True)
        self.list_goals.clear()
        if not self.community.goals:
            self.list_goals.addItem("Todavía no creaste ninguna meta.")
            self.list_goals.item(0).setFlags(Qt.NoItemFlags)
        for g in self.community.goals:
            pct = round(100 * g["current"] / g["target"]) if g["target"] else 0
            mark = "○" if g.get("done") else " "
            item = QListWidgetItem(f"{mark} {g['label']}  —  {g['current']} / {g['target']}  ({pct}%)  ·  "
                                   f"{GOAL_KIND_NAMES.get(g['kind'], g['kind'])}")
            item.setData(Qt.UserRole, g["id"])
            self.list_goals.addItem(item)
            if g["id"] == selected:
                self.list_goals.setCurrentItem(item)
        self.list_goals.blockSignals(False)
        self._sync_goal_buttons()

    # ------------------------------------------------------------------
    # Ranking
    # ------------------------------------------------------------------
    def create_board_page(self):
        body, lay = ui.page_body()
        lb = self.cfg["leaderboard"]

        show = ui.Panel("Qué se muestra")
        form = ui.FormGrid()
        checks = []
        for key, name, _unit in BOARDS:
            cb = QCheckBox(name)
            cb.setChecked(key in lb.get("boards", []))
            cb.toggled.connect(lambda v, k=key: self._toggle_board(k, v))
            checks.append(cb)
        form.add_row("Rankings", ui.column(*checks, stretch_end=False, spacing=6), align_top=True)
        seg = ui.Segmented([("session", "Esta transmisión"), ("always", "De siempre")], lb.get("scope", "session"))
        seg.changed.connect(lambda v: (lb.__setitem__("scope", v), self._save(resend=True)))
        form.add_row("Cuenta", seg)
        sp_size = QSpinBox()
        sp_size.setRange(3, 10)
        sp_size.setValue(int(lb.get("size", 5)))
        sp_size.valueChanged.connect(lambda v: (lb.__setitem__("size", v), self._save(resend=True)))
        form.add_row("Puestos", sp_size)
        sp_rotate = QSpinBox()
        sp_rotate.setRange(4, 120)
        sp_rotate.setSuffix(" s")
        sp_rotate.setValue(int(lb.get("rotate", 12)))
        sp_rotate.valueChanged.connect(lambda v: (lb.__setitem__("rotate", v), self._save(resend=True)))
        form.add_row("Cambia cada", sp_rotate)
        self.inp_ignore = QLineEdit(", ".join(lb.get("ignore", [])))
        self.inp_ignore.setPlaceholderText("usuarios separados por coma")
        self.inp_ignore.editingFinished.connect(self._save_ignore)
        form.add_row("Ignorar (bots)", self.inp_ignore)
        show.add(form)
        show.add(ui.note("Si marcás más de un ranking, el overlay los va alternando. «Esta transmisión» arranca de "
                         "cero cada vez que abrís la app."))

        self.list_board = QListWidget()
        self.list_board.setMinimumHeight(180)
        self.list_board.setSelectionMode(QAbstractItemView.NoSelection)
        self.cmb_board = QComboBox()
        for key, name, _unit in BOARDS:
            self.cmb_board.addItem(name, key)
        self.cmb_board.currentIndexChanged.connect(self._refresh_board)
        now = ui.Panel("Puestos ahora")
        now.add(self.cmb_board)
        now.add(self.list_board)
        self.lbl_board = ui.status_text()
        now.add(ui.button_row(
            ui.button("Reiniciar transmisión", on_click=lambda: self._reset_board("session")),
            ui.button("Borrar histórico", "danger", on_click=lambda: self._reset_board("always")),
        ))
        now.add(self.lbl_board)

        lay.addLayout(ui.columns([show], [now], stretches=[1, 1]))
        self._refresh_board()
        self.community.state_changed.connect(self._refresh_board)
        return body

    def _toggle_board(self, key, on):
        boards = list(self.cfg["leaderboard"].get("boards", []))
        if on and key not in boards:
            boards.append(key)
        elif not on and key in boards:
            boards.remove(key)
        # mantiene el orden de la lista, no el de los clics
        self.cfg["leaderboard"]["boards"] = [k for k, _, _ in BOARDS if k in boards]
        self._save(resend=True)

    def _save_ignore(self):
        names = [n.strip().lower() for n in self.inp_ignore.text().split(",") if n.strip()]
        self.cfg["leaderboard"]["ignore"] = names
        self._save()

    def _refresh_board(self):
        if not hasattr(self, "list_board"):
            return
        key = self.cmb_board.currentData()
        rows = self.community.leaderboard(key, size=10)
        unit = dict((k, u) for k, _, u in BOARDS)[key]
        self.list_board.clear()
        if not rows:
            self.list_board.addItem("Todavía no hay datos.")
        for i, r in enumerate(rows, start=1):
            self.list_board.addItem(f"{i}.  @{r['name']}  —  {r['value']} {unit}")

    def _reset_board(self, scope):
        self.community.reset_leaderboard(scope)
        ui.set_status_text(self.lbl_board, "ok", "Ranking de esta transmisión reiniciado." if scope == "session"
                           else "Histórico borrado.")
        self._save()

    # ------------------------------------------------------------------
    # Pantalla
    # ------------------------------------------------------------------
    def create_display_page(self):
        body, lay = ui.page_body()
        cfg = self.cfg

        general = ui.Panel("General")
        form = ui.FormGrid()
        self.cb_enabled = QCheckBox("Votaciones y metas activas (cuentan chat, votos y eventos)")
        self.cb_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_enabled.toggled.connect(self._set_enabled)
        form.add_full(self.cb_enabled)
        plats = cfg.setdefault("platforms", {})
        checks = []
        for key, name in PLATFORMS:
            cb = QCheckBox(name)
            cb.setChecked(bool(plats.get(key, True)))
            cb.toggled.connect(lambda v, k=key: (plats.__setitem__(k, v), self._save()))
            checks.append(cb)
        form.add_row("Plataformas", ui.inline(*checks, spacing=14))
        seg = ui.Segmented([("lacquer", "Laca"), ("paper", "Papel")], cfg.get("style", "lacquer"))
        seg.changed.connect(lambda v: (cfg.__setitem__("style", v), self._save(resend=True)))
        form.add_row("Estilo", seg)
        general.add(form)

        where = ui.Panel("Dónde aparece cada cosa", actions=[
            ui.button("Volver a lo normal", "ghost", "small", on_click=self._reset_layout),
        ])
        where.add(ui.label("Hacé clic en la zona de la pantalla donde va cada una. Los márgenes la separan del "
                           "borde y el tamaño la agranda o la achica.", "muted", wrap=True))
        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(8)
        for col, text in enumerate(("", "Lugar", "Margen a los lados", "Margen arriba y abajo", "Tamaño")):
            grid.addWidget(ui.label(text, "fieldLabel"), 0, col)
        self.layout_widgets = {}
        current = layout_of(cfg)
        for row, (key, name) in enumerate(ELEMENTS, 1):
            picker = PositionGrid(current[key]["pos"])
            picker.changed.connect(lambda pos, k=key: self._set_layout(k, "pos", pos))
            spins = {}
            for field, low, high, suffix in (("mx", 0, 800, " px"), ("my", 0, 500, " px"), ("scale", 40, 250, " %")):
                sp = QSpinBox()
                sp.setRange(low, high)
                sp.setSingleStep(5 if field == "scale" else 4)
                sp.setSuffix(suffix)
                sp.setValue(current[key][field])
                sp.valueChanged.connect(lambda v, k=key, f=field: self._set_layout(k, f, int(v)))
                spins[field] = sp
            grid.addWidget(ui.label(name), row, 0)
            grid.addWidget(picker, row, 1)
            grid.addWidget(spins["mx"], row, 2)
            grid.addWidget(spins["my"], row, 3)
            grid.addWidget(spins["scale"], row, 4)
            self.layout_widgets[key] = (picker, spins)
        grid.setColumnStretch(5, 1)
        where.add(grid)
        where.add(ui.note("Si dos cosas van en la misma zona, se apilan. Los cambios se ven al instante en la "
                          "vista previa y en OBS."))

        sources = ui.Panel("Fuentes para OBS")
        sources.add(ui.note("Cada una es una fuente de navegador de pantalla completa (1920×1080). «Todo junto» "
                            "trae las cuatro cosas en una sola fuente, cada una en su lugar."))
        for path, name in PAGES:
            sources.add(ui.label(name, "muted"))
            sources.add(self.hub.obs_link("community", path))

        self.cmb_preview = QComboBox()
        for path, name in PAGES:
            self.cmb_preview.addItem(name, path)
        self.view = self.hub.make_preview_view()
        self.view.setMinimumHeight(300)
        self.preview_entry = self.hub.register_preview(self.view, "community", PAGES[0][0])
        self.cmb_preview.currentIndexChanged.connect(self._change_preview)
        preview = ui.Panel("Vista previa")
        preview.add(self.cmb_preview)
        preview.add(self.hub.preview_frame(self.view))
        self.lbl_demo = ui.status_text()
        preview.add(ui.button_row(ui.button("Mostrar datos de ejemplo", on_click=self._demo)))
        preview.add(self.lbl_demo)

        lay.addLayout(ui.columns([general, where, sources], [preview], stretches=[1, 1]))
        return body

    def _set_layout(self, key, field, value):
        layout = layout_of(self.cfg)
        layout[key][field] = value
        self.cfg["layout"] = layout
        self._save(resend=True)

    def _reset_layout(self):
        self.cfg["layout"] = {}
        for key, (picker, spins) in self.layout_widgets.items():
            picker.set_pos(DEFAULT_LAYOUT[key]["pos"])
            for field, sp in spins.items():
                sp.blockSignals(True)
                sp.setValue(DEFAULT_LAYOUT[key][field])
                sp.blockSignals(False)
        self._save(resend=True)

    def _set_enabled(self, value):
        self.cfg["enabled"] = value
        self.hub.set_status("community.enabled", "ok" if value else "idle", "Activo" if value else "Apagado")
        self._save(resend=True)

    def _change_preview(self):
        self.hub.change_preview(self.preview_entry, self.cmb_preview.currentData())

    def _demo(self):
        if not self.hub.socket_connected():
            ui.set_status_text(self.lbl_demo, "warn", "El servidor no está conectado.")
            return
        started = []
        if not self.community.poll:
            self.community.start_poll("¿Qué jugamos después?", ["Terror", "Carreras", "Aventura"], seconds=30)
            started.append("encuesta")
        if not self.community.pred:
            self.community.start_prediction("¿Pasa el jefe a la primera?", ["Sí", "No"], seconds=30)
            started.append("predicción")
        for who, msg in (("ana", "1"), ("beto", "2"), ("cami", "1"), ("dani", "1"), ("eli", "3")):
            self.community.handle_chat({"platform": "kick", "username": who, "message": msg, "badges": []})
        ui.set_status_text(self.lbl_demo, "ok", "Se abrió una " + " y una ".join(started) + " con votos de ejemplo."
                           if started else "Ya hay una encuesta y una predicción en curso.")

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Votaciones y metas")
        doc.paragraph("Encuestas, predicciones, metas y rankings con los datos del chat y de las alertas, "
                      "para mostrar en OBS.")
        doc.steps([
            "En **Pantalla** copiá los tres links y agregalos a OBS como fuentes de navegador de 1920×1080: "
            "encuesta y predicción, metas y ranking.",
            "En **Votaciones** escribí la pregunta y las opciones, y tocá **Abrir**. El chat vota con el número.",
            "Al terminar una predicción, marcá qué pasó con **Ganó…**: los que acertaron suman en el ranking.",
            "En **Metas** creá barras que avanzan solas con follows, subs, regalos, donaciones o bits.",
            "En **Ranking** elegí qué se muestra: los que más chatean, regalan subs, donan o aciertan.",
        ])
        doc.heading("Desde el chat")
        doc.bullets([
            "`!encuesta ¿Pregunta? | Opción A | Opción B` abre una encuesta (solo mods).",
            "`!encuesta cerrar` y `!encuesta cancelar` la terminan.",
            "`!prediccion ¿Pregunta? | Sí | No`, `!prediccion cerrar` y `!prediccion ganador 1` (solo mods).",
        ])
        doc.note("Mientras el Chaos Mod está votando, los números del chat cuentan para el Chaos. Si hay una "
                 "encuesta abierta al mismo tiempo, votá con «!1», «!2»… o escribiendo la opción.")
        doc.note("Los rankings no cuentan los mensajes que empiezan con «!» ni los de los bots que ignorás en "
                 "**Ranking**. Las metas y los rankings se guardan solos y entran en la copia de seguridad.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
