"""Pestañas de la sección Emotes: efectos en pantalla (combos y lluvia) y biblioteca de 7TV.

La lógica vive en emotes.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

from PySide6.QtCore import QSize, Qt, QUrl
from PySide6.QtGui import QIcon, QPixmap
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QHeaderView,
    QLineEdit,
    QListView,
    QListWidget,
    QListWidgetItem,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
)

import ui_kit as ui
from emotes import KIND_NAMES, EmoteLibrary

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))
POSITIONS = (("bottom-left", "Abajo a la izquierda"), ("bottom-right", "Abajo a la derecha"),
             ("top-left", "Arriba a la izquierda"), ("top-right", "Arriba a la derecha"),
             ("top", "Arriba al centro"), ("bottom", "Abajo al centro"), ("center", "Centro"))
ICON_SIZE = 36
MAX_GRID = 600   # emotes dibujados a la vez en la grilla (el resto aparece al buscar)


class EmotesUI:
    """Arma las pestañas de Emotes. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.cfg = hub.settings["emotes"]
        self.library = hub.emote_library
        self.tracker = hub.emote_tracker
        self.net = QNetworkAccessManager()
        self._icons: dict[str, QIcon] = {}
        self._icon_requests: set[str] = set()
        self.library.changed.connect(self._on_library_changed)
        self.library.busy_changed.connect(self._on_busy)
        self.library.log.connect(self._log)
        self.tracker.log.connect(self._log)
        self.tracker.stats_changed.connect(self._refresh_top)

    def _save(self):
        self.hub.schedule_settings_save()

    def _spin(self, key, lo, hi, suffix, special=None):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        if special:
            sp.setSpecialValueText(special)
        sp.setValue(int(self.cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: (self.cfg.__setitem__(key, v), self._save()))
        return sp

    def _check(self, text, key, default=True):
        cb = QCheckBox(text)
        cb.setChecked(bool(self.cfg.get(key, default)))
        cb.toggled.connect(lambda v: (self.cfg.__setitem__(key, v), self._save()))
        return cb

    # ------------------------------------------------------------------
    # Panel: efectos en pantalla
    # ------------------------------------------------------------------
    def create_effects_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()

        # Estado general
        general = ui.Panel("Efectos en pantalla", "演出")
        form = ui.FormGrid()
        self.cb_enabled = QCheckBox("Mostrar combos y lluvia de emotes en OBS")
        self.cb_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_enabled.toggled.connect(self._set_enabled)
        form.add_full(self.cb_enabled)
        form.add_spacing(2)
        plats = cfg.setdefault("platforms", {})
        checks = []
        for key, name in PLATFORMS:
            cb = QCheckBox(name)
            cb.setChecked(bool(plats.get(key, True)))
            cb.toggled.connect(lambda v, k=key: (plats.__setitem__(k, v), self._save()))
            checks.append(cb)
        form.add_row("Plataformas", ui.inline(*checks, spacing=14))
        form.add_full(self._check("Contar también los emotes de Kick, Twitch y YouTube", "native"))
        inp_blocked = QLineEdit(", ".join(cfg.get("blocked", [])))
        inp_blocked.setPlaceholderText("separados por coma")
        inp_blocked.editingFinished.connect(lambda: (cfg.__setitem__(
            "blocked", [w.strip() for w in inp_blocked.text().split(",") if w.strip()]), self._save()))
        form.add_row("Emotes ignorados", inp_blocked)
        general.add(form)
        self.lbl_test = ui.status_text()
        general.add(ui.button_row(
            ui.button("Probar combo", on_click=lambda: self._test(self.tracker.test_combo)),
            ui.button("Probar lluvia", on_click=lambda: self._test(self.tracker.test_rain)),
        ))
        general.add(self.lbl_test)

        # Combos
        combo = ui.Panel("Combos", "コンボ")
        form = ui.FormGrid()
        form.add_full(self._check("Mostrar combos", "combo_enabled"))
        form.add_row("Aparece desde", self._spin("combo_min", 2, 100, " usuarios"))
        form.add_row("Se corta tras", self._spin("combo_timeout", 2, 60, " s sin el emote"))
        form.add_full(self._check("Cada usuario suma una sola vez por combo", "combo_one_per_user"))
        cmb_pos = QComboBox()
        for value, text in POSITIONS:
            cmb_pos.addItem(text, value)
        cmb_pos.setCurrentIndex(max(0, cmb_pos.findData(cfg.get("combo_position", "bottom-left"))))
        cmb_pos.currentIndexChanged.connect(lambda _: (cfg.__setitem__("combo_position", cmb_pos.currentData()),
                                                      self._save()))
        form.add_row("Posición", cmb_pos)
        combo.add(form)
        combo.add(ui.note("Un combo es el mismo emote usado por varios usuarios seguidos; "
                          "en pantalla se ve el emote con la cuenta (×12)."))

        # Lluvia
        rain = ui.Panel("Lluvia de emotes", "エモートの雨")
        form = ui.FormGrid()
        form.add_full(self._check("Hacer llover un emote cuando se usa mucho", "rain_enabled"))
        form.add_row("Cuando lo usan", self._spin("rain_threshold", 2, 200, " usuarios"))
        form.add_row("En", self._spin("rain_window", 3, 120, " segundos"))
        form.add_row("Cantidad", self._spin("rain_amount", 5, 150, " emotes"))
        form.add_row("Repetir el mismo tras", self._spin("rain_cooldown", 0, 600, " s", "Sin espera"))
        seg = ui.Segmented([("fall", "Cae"), ("rise", "Sube")], cfg.get("rain_style", "fall"))
        seg.changed.connect(lambda v: (cfg.__setitem__("rain_style", v), self._save()))
        form.add_row("Movimiento", seg)
        rain.add(form)

        # Link para OBS
        obs = ui.Panel("Link para OBS", "OBS用URL")
        obs.add(self.hub.obs_link("emotes"))
        obs.add(ui.note("Fuente de navegador de pantalla completa (1920×1080), arriba de todo."))

        # Más usados
        self.list_top = QListWidget()
        self.list_top.setIconSize(QSize(28, 28))
        self.list_top.setMinimumHeight(170)
        self.list_top.setSelectionMode(QAbstractItemView.NoSelection)
        top = ui.Panel("Más usados", "人気", actions=[
            ui.button("Reiniciar", "ghost", "small", on_click=self.tracker.reset_stats),
        ])
        top.add(self.list_top)
        top.add(ui.note("Cuenta desde que se abrió la app."))

        self.list_log = ui.log_list(130)
        log = ui.Panel("Actividad", "履歴", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)

        lay.addLayout(ui.columns([general, combo, rain], [obs, top, log], stretches=[1, 1]))
        self._refresh_top()
        return body

    def _set_enabled(self, value):
        self.cfg["enabled"] = bool(value)
        self._save()
        self.hub.refresh_tool_states()

    def sync_enabled(self):
        if hasattr(self, "cb_enabled"):
            self.cb_enabled.blockSignals(True)
            self.cb_enabled.setChecked(bool(self.cfg.get("enabled", True)))
            self.cb_enabled.blockSignals(False)

    def _test(self, fn):
        if not self.hub.socket_connected():
            ui.set_status_text(self.lbl_test, "warn", "El servidor no está conectado.")
        elif fn():
            ui.set_status_text(self.lbl_test, "ok", "Enviado al overlay.")
        else:
            ui.set_status_text(self.lbl_test, "warn", "No hay emotes cargados para probar.")

    def _refresh_top(self):
        if not hasattr(self, "list_top"):
            return
        self.list_top.clear()
        top = self.tracker.top(10)
        if not top:
            self.list_top.addItem("Todavía no se usaron emotes.")
            return
        for i, (name, count) in enumerate(top, start=1):
            item = QListWidgetItem(f"{i}.  {name}  ×{count}")
            item.setIcon(self._icon(name, self.tracker.urls.get(name, "")))
            item.setData(Qt.UserRole, name)
            self.list_top.addItem(item)

    def _log(self, line, ok=True):
        if hasattr(self, "list_log"):
            from datetime import datetime
            ui.append_log(self.list_log, f"[{datetime.now():%H:%M:%S}] {line}", limit=300)

    # ------------------------------------------------------------------
    # 7TV: fuentes y biblioteca
    # ------------------------------------------------------------------
    def create_library_page(self):
        body, lay = ui.page_body()

        add = ui.Panel("Cargar desde 7TV", "7TVから追加", actions=[
            ui.button("Actualizar todo", "ghost", "small", on_click=self.library.refresh),
        ])
        self.inp_link = QLineEdit()
        self.inp_link.setPlaceholderText("https://7tv.app/emote-sets/…  ·  /users/…  ·  /emotes/…")
        self.inp_link.returnPressed.connect(self._add_link)
        add.add(ui.inline(self.inp_link, ui.button("Agregar", "primary", on_click=self._add_link),
                          stretch_end=False))
        self.lbl_add = ui.status_text()
        add.add(self.lbl_add)
        add.add(ui.note("Sirve el link de un set de emotes, de un usuario (carga su set activo) o de "
                        "un emote suelto. Los emotes se ven en el MultiChat y en los efectos."))
        cb_global = QCheckBox("Incluir los emotes globales de 7TV")
        cb_global.setChecked(bool(self.cfg.get("include_global", False)))
        cb_global.toggled.connect(lambda v: (self.cfg.__setitem__("include_global", v), self._save(),
                                             self.library.refresh()))
        add.add(cb_global)

        sources = ui.Panel("Fuentes", "読み込み元")
        self.tbl_sources = QTableWidget(0, 5)
        self.tbl_sources.setHorizontalHeaderLabels(["Usar", "Tipo", "Nombre", "Emotes", ""])
        self.tbl_sources.verticalHeader().setVisible(False)
        self.tbl_sources.setSelectionMode(QAbstractItemView.NoSelection)
        self.tbl_sources.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.tbl_sources.setMinimumHeight(170)
        header = self.tbl_sources.horizontalHeader()
        header.setSectionResizeMode(2, QHeaderView.Stretch)
        for col in (0, 1, 3):
            header.setSectionResizeMode(col, QHeaderView.ResizeToContents)
        sources.add(self.tbl_sources)
        sources.add(ui.note("Si dos fuentes tienen un emote con el mismo nombre, gana la de más abajo."))

        grid = ui.Panel("Biblioteca", "ライブラリ")
        self.inp_search = QLineEdit()
        self.inp_search.setPlaceholderText("Buscar emote…")
        self.inp_search.textChanged.connect(self._fill_grid)
        self.lbl_count = ui.label("", "muted")
        grid.add(ui.inline(self.inp_search, self.lbl_count, stretch_end=False))
        self.grid = QListWidget()
        self.grid.setViewMode(QListView.IconMode)
        self.grid.setResizeMode(QListView.Adjust)
        self.grid.setMovement(QListView.Static)
        self.grid.setIconSize(QSize(ICON_SIZE, ICON_SIZE))
        self.grid.setGridSize(QSize(ICON_SIZE + 52, ICON_SIZE + 30))
        self.grid.setUniformItemSizes(True)
        self.grid.setWordWrap(False)
        self.grid.setMinimumHeight(300)
        self.grid.setSelectionMode(QAbstractItemView.NoSelection)
        grid.add(self.grid, 1)

        lay.addLayout(ui.columns([add, sources], [grid], stretches=[2, 3]))
        self._fill_sources()
        self._fill_grid()
        return body

    def _add_link(self):
        error = self.library.add_source(self.inp_link.text())
        if error:
            ui.set_status_text(self.lbl_add, "warn", error)
            return
        self.inp_link.clear()
        self._save()
        ui.set_status_text(self.lbl_add, "idle", "Cargando desde 7TV…")
        self._fill_sources()

    def _on_busy(self, busy):
        if hasattr(self, "lbl_add") and busy:
            ui.set_status_text(self.lbl_add, "idle", "Cargando desde 7TV…")

    def _on_library_changed(self):
        self._save()   # las fuentes guardan su nombre al cargarse
        self.hub.emit_socket("emotes_updated", {})
        if hasattr(self, "lbl_add"):
            errors = [s for s in self.library.status.values() if s.get("error")]
            if errors:
                ui.set_status_text(self.lbl_add, "warn",
                                   f"{len(self.library.emotes)} emotes; {len(errors)} fuente(s) con error.")
            else:
                ui.set_status_text(self.lbl_add, "ok", f"{len(self.library.emotes)} emotes cargados.")
            self._fill_sources()
            self._fill_grid()

    def _fill_sources(self):
        sources = self.cfg.get("sources", [])
        self.tbl_sources.setRowCount(len(sources))
        for row, src in enumerate(sources):
            cb = QCheckBox()
            cb.setChecked(bool(src.get("enabled", True)))
            cb.toggled.connect(lambda v, r=row: (self.library.set_source_enabled(r, v), self._save()))
            self.tbl_sources.setCellWidget(row, 0, cb)
            self.tbl_sources.setItem(row, 1, QTableWidgetItem(KIND_NAMES.get(src.get("kind"), "")))
            name = QTableWidgetItem(src.get("label") or src.get("id"))
            name.setToolTip(src.get("id"))
            self.tbl_sources.setItem(row, 2, name)
            status = self.library.status.get(EmoteLibrary.source_key(src), {})
            if status.get("error"):
                count = QTableWidgetItem("Error")
                count.setToolTip(status["error"])
            elif not src.get("enabled", True):
                count = QTableWidgetItem("—")
            else:
                count = QTableWidgetItem(str(status.get("count", "…")))
            self.tbl_sources.setItem(row, 3, count)
            btn = ui.button("Quitar", "danger", "small", on_click=lambda _=False, r=row: self._remove(r))
            self.tbl_sources.setCellWidget(row, 4, btn)
            btn.ensurePolished()
            self.tbl_sources.setColumnWidth(4, btn.sizeHint().width() + 14)
        self.tbl_sources.resizeRowsToContents()

    def _remove(self, row):
        self.library.remove_source(row)
        self._save()
        self._fill_sources()

    def _fill_grid(self, *_):
        if not hasattr(self, "grid"):
            return
        query = self.inp_search.text().strip().lower()
        names = sorted(self.library.emotes, key=str.lower)
        if query:
            names = [n for n in names if query in n.lower()]
        total = len(names)
        self.grid.clear()
        for name in names[:MAX_GRID]:
            info = self.library.emotes[name]
            item = QListWidgetItem(self._icon(name, info["url"]), name)
            item.setToolTip(name)
            item.setTextAlignment(Qt.AlignHCenter | Qt.AlignTop)
            self.grid.addItem(item)
        shown = min(total, MAX_GRID)
        self.lbl_count.setText(f"{total} emotes" if shown == total else f"{shown} de {total} (buscá para ver más)")

    # --- Íconos de los emotes (1x de 7TV o el que llegue) ---
    def _icon(self, name, url):
        key = url
        if key in self._icons:
            return self._icons[key]
        if url and key not in self._icon_requests:
            self._icon_requests.add(key)
            small = url.replace("/2x.webp", "/1x.webp")
            reply = self.net.get(QNetworkRequest(QUrl(small)))
            reply.finished.connect(lambda r=reply, k=key: self._icon_loaded(r, k))
        return QIcon()

    def _icon_loaded(self, reply, key):
        data = bytes(reply.readAll())
        reply.deleteLater()
        pix = QPixmap()
        if not data or not pix.loadFromData(data):
            return
        icon = QIcon(pix)
        self._icons[key] = icon
        for lst in (getattr(self, "grid", None), getattr(self, "list_top", None)):
            if lst is None:
                continue
            for i in range(lst.count()):
                item = lst.item(i)
                name = item.data(Qt.UserRole) if lst is self.list_top else item.text()
                info = self.library.emotes.get(name) or {}
                url = info.get("url") or self.tracker.urls.get(name, "")
                if url == key:
                    item.setIcon(icon)

    # ------------------------------------------------------------------
    # Vista previa e información
    # ------------------------------------------------------------------
    def create_preview_page(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Vista previa del overlay. Usá «Probar combo» y «Probar lluvia» en el Panel.",
                               "muted"))
        self.view = self.hub.make_preview_view()
        self.hub.register_preview(self.view, "emotes")
        lay.addWidget(self.hub.preview_frame(self.view), 1)
        return body

    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa", "使い方")
        doc.steps([
            "En **Emotes 7TV**, pegá el link de tu set de emotes (o de tu usuario de 7TV) y tocá *Agregar*. "
            "Podés sumar varios links y apagar los que no uses.",
            "Esos emotes se ven en el **MultiChat** y cuentan para los efectos.",
            "En OBS: agregá una *Fuente de navegador* de pantalla completa con el link del **Panel**.",
        ])
        doc.heading("Efectos", "演出")
        doc.bullets([
            "**Combo**: cuando varios usuarios mandan el mismo emote seguido, aparece el emote con la "
            "cuenta. Se corta cuando pasan unos segundos sin que nadie lo use.",
            "**Lluvia**: si muchos usuarios distintos usan un emote en pocos segundos, llueve en pantalla.",
            "Cuentan los emotes de 7TV y, si lo dejás tildado, los propios de Kick, Twitch y YouTube.",
        ])
        doc.note("Los efectos cuentan usuarios distintos: una sola persona mandando el mismo emote no "
                 "dispara nada.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
