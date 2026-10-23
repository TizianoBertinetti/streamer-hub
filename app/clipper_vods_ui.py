"""Clipper → VODs: buscar momentos en directos ya terminados."""
from __future__ import annotations

import time

from PySide6.QtCore import Qt, Slot
from PySide6.QtWidgets import (
    QComboBox, QLineEdit, QListView, QListWidget,
    QProgressBar,
)

import clip_vod
import ui_kit as ui
from clip_widgets import VodGraph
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


class ClipperVodsMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # VODs (streams que ya terminaron)
    # ------------------------------------------------------------------
    def create_vod_page(self):
        body, lay = ui.page_body()

        find = ui.Panel("Buscar un VOD")
        self.inp_vod = QLineEdit()
        self.inp_vod.setPlaceholderText("Canal de Kick o link de un VOD")
        self.inp_vod.returnPressed.connect(self._find_vods)
        form = ui.FormGrid()
        form.add_row("Canal o link", self.inp_vod)
        find.add(form)
        self.btn_find_vods = ui.button("Ver VODs", "primary", on_click=self._find_vods)
        find.add(ui.button_row(self.btn_find_vods))
        self.lbl_vods = ui.status_text()
        find.add(self.lbl_vods)
        self.list_vods = QListWidget()
        self.list_vods.setMinimumHeight(260)
        self.list_vods.setWordWrap(True)
        self.list_vods.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.list_vods.setResizeMode(QListView.Adjust)
        self.list_vods.currentRowChanged.connect(self._on_vod_selected)
        find.add(self.list_vods, 1)

        scan = ui.Panel("Analizar")
        self.lbl_vod_sel = ui.label("Elegí un VOD de la lista.", "muted", wrap=True)
        self.lbl_vod_sel.setMinimumWidth(10)
        scan.add(self.lbl_vod_sel)
        self.cb_vod_count = QComboBox()
        for key, text in clip_vod.MODES:
            self.cb_vod_count.addItem(text, key)
        self.cb_vod_count.setCurrentIndex(max(0, self.cb_vod_count.findData(self.cfg.get("vod_count", "fuertes"))))
        self.cb_vod_count.currentIndexChanged.connect(lambda *_: self._set("vod_count", self.cb_vod_count.currentData()))
        form = ui.FormGrid()
        form.add_row("Sacar", self.cb_vod_count,
                     hint="Fuertes: el chat a 4 veces lo normal o más, un grito parecido, o los dos juntos. "
                          "Largo, sensibilidad, calidad y voz: en Preferencias.")
        scan.add(form)
        self.btn_scan = ui.button("Buscar momentos", "primary", on_click=self._scan_vod)
        self.btn_scan_cancel = ui.button("Cancelar", on_click=self._cancel_vod)
        self.btn_scan_cancel.hide()
        scan.add(ui.button_row(self.btn_scan, self.btn_scan_cancel))
        self.bar_vod = QProgressBar()
        self.bar_vod.setRange(0, 1000)
        self.bar_vod.setTextVisible(False)
        self.bar_vod.setFixedHeight(6)
        self.bar_vod.hide()
        scan.add(self.bar_vod)
        self.lbl_scan = ui.status_text()
        scan.add(self.lbl_scan)
        scan.add(ui.label("Chat (barras) y voz (línea) a lo largo del VOD", "fieldLabel"))
        self.graph_vod = VodGraph()
        scan.add(self.graph_vod)
        self.list_vod_log = ui.log_list(150)
        scan.add(self.list_vod_log)
        scan.add(ui.note("Se mide el chat de todo el stream y, a la vez, se escucha el audio (de la versión "
                         "más liviana) para encontrar gritos y carcajadas. Después se baja solo el video de "
                         "los momentos elegidos. Un VOD de 12 horas tarda unos 15 minutos en total."))

        lay.addLayout(ui.columns([find], [scan], stretches=[2, 3]))
        self._sync_vod_buttons()
        return body

    @staticmethod
    def _vod_text(v):
        when = time.strftime("%d/%m/%Y %H:%M", time.localtime(v["start"])) if v.get("start") else ""
        h, m = divmod(int(v.get("duration", 0)) // 60, 60)
        length = f"{h} h {m:02d} min" if h else f"{m} min"
        views = f" · {v['views']:,} vistas".replace(",", ".") if v.get("views") else ""
        return f"{v.get('title') or 'Sin título'}\n{when} · {length}{views}"

    def _find_vods(self):
        slug, uuid = clip_vod.parse_vod_link(self.inp_vod.text())
        if not slug and not uuid:
            ui.set_status_text(self.lbl_vods, "warn", "Escribí el nombre del canal o pegá el link de un VOD.")
            return
        self.btn_find_vods.setEnabled(False)
        ui.set_status_text(self.lbl_vods, "idle", "Buscando…")

        def done(result):
            self.btn_find_vods.setEnabled(True)
            if isinstance(result, Exception):
                gone = getattr(result, "code", 0) == 404
                ui.set_status_text(self.lbl_vods, "error", "No existe ese canal o VOD." if gone
                                   else f"No se pudo leer Kick: {result}")
                return
            self.vods = result
            self.list_vods.clear()
            for v in result:
                self.list_vods.addItem(self._vod_text(v))
            if result:
                who = result[0].get("name") or slug
                ui.set_status_text(self.lbl_vods, "ok", f"{len(result)} VOD(s) de {who}.")
                self.list_vods.setCurrentRow(0)
            else:
                ui.set_status_text(self.lbl_vods, "warn", "Ese canal no tiene VODs guardados.")
                self._on_vod_selected(-1)
        self.bridge.run(lambda: [clip_vod.fetch_vod(uuid)] if uuid else clip_vod.list_vods(slug), done)

    def _selected_vod(self):
        row = self.list_vods.currentRow() if hasattr(self, "list_vods") else -1
        return self.vods[row] if 0 <= row < len(self.vods) else None

    def _on_vod_selected(self, _row):
        v = self._selected_vod()
        if v is None:
            self.lbl_vod_sel.setText("Elegí un VOD de la lista.")
        else:
            self.lbl_vod_sel.setText(f"{v.get('name', '')} · " + self._vod_text(v).replace("\n", " · "))
        if not (self.vod_job and self.vod_job.running):
            self.graph_vod.clear()
            self.graph_vod.duration = v["duration"] if v else 0
        self._sync_vod_buttons()

    def _sync_vod_buttons(self):
        running = bool(self.vod_job and self.vod_job.running)
        self.btn_scan.setEnabled(not running and self._selected_vod() is not None)
        self.btn_scan_cancel.setVisible(running)
        self.bar_vod.setVisible(running)

    def _scan_vod(self):
        vod = self._selected_vod()
        if vod is None:
            return
        job = self.engine.scan_vod(vod, self.cb_vod_count.currentData())
        if job is None:
            ui.set_status_text(self.lbl_scan, "warn", "Ya se está analizando otro VOD.")
            return
        self.vod_job = job
        self._vod_marks = []
        self.graph_vod.clear()
        self.graph_vod.duration = vod["duration"]
        self.list_vod_log.clear()
        job.status.connect(self._on_vod_status)
        job.series.connect(self._on_vod_series)
        job.voice_series.connect(self.graph_vod.set_voice)
        job.moment_found.connect(self._on_vod_moment)
        job.clip_cut.connect(self._on_vod_clip)
        job.finished.connect(self._on_vod_finished)
        self._vod_started = time.time()
        self._sync_vod_buttons()

    def _cancel_vod(self):
        if self.vod_job:
            self.vod_job.cancel()
            ui.set_status_text(self.lbl_scan, "idle", "Cancelando…")

    @Slot(str, float)
    def _on_vod_status(self, text, frac):
        ui.set_status_text(self.lbl_scan, "idle", text)
        self.bar_vod.setRange(0, 0 if frac < 0 else 1000)
        if frac >= 0:
            self.bar_vod.setValue(int(frac * 1000))

    @Slot(object)
    def _on_vod_series(self, values):
        self.graph_vod.set_values(values)

    @Slot(object)
    def _on_vod_moment(self, m):
        job = self.vod_job
        if job and job.vod.get("duration"):
            self._vod_marks.append(m.vod["at"] / job.vod["duration"])
            self.graph_vod.set_marks(self._vod_marks)
        at = int(m.vod["at"])
        ui.append_log(self.list_vod_log, f"○ {at // 3600}:{at % 3600 // 60:02d}:{at % 60:02d} — {m.label}")

    @Slot(object, str, float)
    def _on_vod_clip(self, m, _path, _length):
        at = int(m.vod["at"])
        ui.append_log(self.list_vod_log, f"○ Clip listo: {at // 3600}:{at % 3600 // 60:02d}:{at % 60:02d}")

    @Slot(bool, str)
    def _on_vod_finished(self, ok, msg):
        mins = (time.time() - getattr(self, "_vod_started", time.time())) / 60
        if ok:
            ui.set_status_text(self.lbl_scan, "ok", f"{msg} ({mins:.0f} min)" if mins >= 1 else msg)
        else:
            ui.set_status_text(self.lbl_scan, "idle" if msg == "Cancelado." else "error", msg)
        self._log(("○ " if ok else "× ") + f"VOD: {msg}")
        self._sync_vod_buttons()
