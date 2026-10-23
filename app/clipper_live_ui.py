"""Clipper → En vivo: vigilar canales de Kick y cortar clips en el momento."""
from __future__ import annotations


from PySide6.QtWidgets import (
    QComboBox, QLineEdit, QMessageBox, QVBoxLayout,
)

import ui_kit as ui
from clipper_sources import QUALITIES
from clipper_common import (  # noqa: F401
    STATE,
    PERMISSIONS,
    THUMB,
    OWN_SOURCES,
    foreign_channels,
    _Bridge,
    open_path,
    SourceRow,
)


class ClipperLiveMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # En vivo
    # ------------------------------------------------------------------
    def create_live_page(self):
        body, lay = ui.page_body()

        add = ui.Panel("Vigilar un canal")
        self.inp_channel = QLineEdit()
        self.inp_channel.setPlaceholderText("Nombre o link del canal de Kick")
        self.inp_channel.returnPressed.connect(self._watch)
        self.cb_quality = QComboBox()
        for key, text in QUALITIES:
            self.cb_quality.addItem(text, key)
        self.cb_quality.setCurrentIndex(max(0, self.cb_quality.findData(self.cfg.get("quality", "best"))))
        form = ui.FormGrid()
        form.add_row("Canal", self.inp_channel)
        form.add_row("Calidad", self.cb_quality)
        add.add(form)
        self.lbl_watch = ui.status_text()
        add.add(ui.button_row(ui.button("Vigilar canal", "primary", on_click=self._watch)))
        add.add(self.lbl_watch)
        add.add(ui.note("Mientras vigila, la app baja el stream todo el tiempo (de 0,6 a 4 GB por hora según "
                        "la calidad) y guarda solo los últimos minutos para poder cortar hacia atrás."))

        watch = ui.Panel("Vigilando", actions=[
            ui.button("Clip de todos", "ghost", "small", on_click=lambda: self.clip_now(None)),
        ])
        self.rows_box = QVBoxLayout()
        self.rows_box.setSpacing(10)
        self.empty_rows = ui.empty_state("Todavía no vigilás ningún canal. Sumá uno a la izquierda, o prendé "
                                         "«Mi stream» en Preferencias para clipear tu propio directo.")
        self.rows_box.addWidget(self.empty_rows)
        watch.add(self.rows_box)

        self.list_log = ui.log_list(200)
        log = ui.Panel("Momentos", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)

        lay.addLayout(ui.columns([add, log], [watch], stretches=[2, 3]))
        self._refresh_live()
        return body

    def _rights_ok(self, names, what: str) -> bool:
        """Antes de vigilar o subir clips de otro canal: avisa una vez por canal (U-21)."""
        own = self.hub.settings.get("kick_profile", "")
        confirmed = self.__dict__.setdefault("_rights_confirmed", set())
        pending = [n for n in foreign_channels(names, own) if n.lower() not in confirmed]
        if not pending:
            return True
        answer = QMessageBox.question(
            self.hub, "Clips de otro canal",
            f"Vas a {what} clips de {', '.join(pending)}.\n\nSubir el contenido de otro streamer sin su "
            "permiso puede violar sus derechos de autor y las reglas de YouTube, TikTok y Kick, y te pueden "
            "bajar el video o sancionar la cuenta.\n\n¿Tenés su permiso?")
        if answer != QMessageBox.Yes:
            return False
        confirmed.update(n.lower() for n in pending)
        return True

    def _watch(self):
        quality = self.cb_quality.currentData()
        if not self._rights_ok([self.inp_channel.text().strip()], "vigilar y cortar"):
            return
        src, error = self.engine.watch_channel(self.inp_channel.text(), quality)
        if error:
            ui.set_status_text(self.lbl_watch, "warn", error)
            return
        self.inp_channel.clear()
        ui.set_status_text(self.lbl_watch, "ok", f"Vigilando {src.name}.")

    def unwatch(self, source_id):
        self.engine.unwatch(source_id)

    def clip_now(self, source_id):
        got = self.engine.clip_now(source_id)
        if not got:
            self._log("△ No hay ningún canal en vivo para clipear.")

    def _refresh_live(self):
        if not hasattr(self, "rows_box"):
            return
        ids = list(self.engine.sources)
        for sid in [s for s in self.rows if s not in ids]:
            row = self.rows.pop(sid)
            row.setParent(None)
            row.deleteLater()
        for sid in ids:
            if sid not in self.rows:
                row = SourceRow(self, self.engine.sources[sid])
                self.rows[sid] = row
                self.rows_box.addWidget(row)
            self.rows[sid].refresh()
        self.empty_rows.setVisible(not ids)
        live = sum(1 for s in self.engine.sources.values() if getattr(s, "live", False))
        if ids:
            self.hub.set_status("clipper", "ok" if live else "idle",
                                f"{live} en vivo" if live else "Nadie en vivo")
        else:
            self.hub.set_status("clipper", "idle", "Sin canales")

    def _log(self, line):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line, newest_first=True)
