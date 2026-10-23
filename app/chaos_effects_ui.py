"""Chaos Mod → Efectos: cuáles pueden salir, su gravedad y frecuencia."""
from __future__ import annotations


import ui_kit as ui
from chaos_levels import RARITIES, RARITY_NAMES, SEVERITIES, SEVERITY_NAMES
from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QAbstractItemView,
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


class ChaosEffectsMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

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
