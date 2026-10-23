"""Herramienta Clipper: vigilar canales, VODs, la biblioteca de clips y el editor.

La lógica vive en clipper.py (momentos), clipper_sources.py (video y chat), clip_vod.py (VODs),
clip_library.py, clip_render.py (ffmpeg), clip_subs.py (subtítulos), clip_export.py (exportar en
cola) y youtube_upload.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
from __future__ import annotations

import os
import shutil
import sys
import tempfile
import threading
import time

from PySide6.QtCore import QObject, QProcess, QSize, Qt, QTimer, QUrl, Signal, Slot
from PySide6.QtGui import QDesktopServices, QIcon, QKeySequence, QPixmap, QShortcut
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QComboBox, QFileDialog, QLabel, QLineEdit, QListView, QListWidget,
    QListWidgetItem, QMessageBox, QPlainTextEdit, QProgressBar, QSizePolicy, QSlider, QSpinBox, QVBoxLayout,
    QWidget,
)

import clip_export
import clip_render as render
import clip_subs as subs
import clip_vod
from hub_paths import PIP_USER
import ui_kit as ui
from clip_widgets import ActivityGraph, RegionPicker, TrimBar, VideoView, VodGraph, clock
from clipper import REASON_NAMES, SENSITIVITY, SENSITIVITY_NAMES
from clipper_sources import QUALITIES
from youtube_upload import PRIVACY, YouTube, YouTubeError, video_url

STATE = {"live": "ok", "starting": "idle", "idle": "idle", "warn": "warn", "error": "error"}
PERMISSIONS = (("all", "Todos"), ("subs", "Subs y mods"), ("mods", "Solo mods"))
THUMB = QSize(168, 94)


OWN_SOURCES = {"", "mi stream", "mi directo"}


def foreign_channels(names, own: str) -> list[str]:
    """Los canales que no son el del streamer (para el aviso de derechos de autor, U-21)."""
    own = (own or "").strip().lower()
    out = []
    for name in names:
        key = (name or "").strip().lower()
        if key not in OWN_SOURCES and key != own and name not in out:
            out.append(name)
    return out


class _Bridge(QObject):
    """Devuelve al hilo principal el resultado de un trabajo hecho en otro hilo."""

    done = Signal(object, object)

    def __init__(self):
        super().__init__()
        self.done.connect(self._call)

    @Slot(object, object)
    def _call(self, callback, result):
        callback(result)

    def run(self, fn, callback):
        def job():
            try:
                result = fn()
            except Exception as e:  # noqa: BLE001 - se muestra en la app
                result = e
            try:
                self.done.emit(callback, result)
            except RuntimeError:
                pass   # la ventana ya se cerró mientras el trabajo seguía: no hay a quién avisarle
        threading.Thread(target=job, daemon=True).start()


def open_path(path):
    if path and os.path.exists(path) and sys.platform == "win32":
        os.startfile(path)  # noqa: S606 - abrir la carpeta o el video con el programa de Windows


class SourceRow(QWidget):
    """Una fila de "Vigilando": nombre, estado, buffer, actividad del chat y acciones."""

    def __init__(self, ui_owner, source):
        super().__init__()
        self.owner = ui_owner
        self.source = source
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 2, 0, 2)
        lay.setSpacing(6)
        self.lbl_name = ui.label(source.name, "strong")
        self.badge = ui.StatusBadge()
        self.btn_clip = ui.button("Clip ahora", size="small", on_click=lambda: ui_owner.clip_now(source.id))
        actions = [self.btn_clip]
        if source.id != "obs":
            actions.append(ui.button("Quitar", "ghost", "small", on_click=lambda: ui_owner.unwatch(source.id)))
        top = ui.inline(self.lbl_name, self.badge, spacing=10)     # termina en un stretch:
        for a in actions:                                           # las acciones quedan a la derecha
            top.addWidget(a)
        lay.addLayout(top)
        self.lbl_info = ui.label("", "muted", wrap=True)
        lay.addWidget(self.lbl_info)
        self.graph = ActivityGraph()
        lay.addWidget(self.graph)
        self.refresh()

    def refresh(self):
        src = self.source
        eng = self.owner.engine
        self.lbl_name.setText(src.name)
        self.badge.set_state(STATE.get(src.status, "idle"), src.status_text)
        parts = []
        if hasattr(src, "buffered"):
            parts.append(f"Guardado {clock(src.buffered(), tenths=False)}")
        if getattr(src, "live", False):
            parts.append(f"retraso {src.delay:.0f} s")
        if src.id != "obs":
            parts.append("chat conectado" if src.chat_ok else "chat sin conectar")
            if src.live and getattr(src, "viewers", 0):
                parts.append(f"{src.viewers:,} viewers".replace(",", "."))
        pend = sum(1 for m in eng.pending if m.source == src.id)
        cut = sum(1 for m in eng.cutting if m.source == src.id)
        if pend or cut:
            parts.append(f"{pend + cut} momento(s) por cortar")
        self.lbl_info.setText(" · ".join(parts))
        det = eng.detectors.get(src.id)
        if det is not None:
            threshold = SENSITIVITY.get(det.sensitivity, SENSITIVITY["normal"])[0]
            level = max(det.baseline or 0, det.MIN_BASE) / det.WINDOW * threshold
            self.graph.set_values(det.history, level)
        self.btn_clip.setEnabled(bool(getattr(src, "live", False)))


class ClipperUI(QObject):
    """Arma las pestañas del Clipper. `hub` es la ventana principal (StreamerHub).
    Es QObject para que las señales que llegan de otros hilos (VODs, exportación) corran acá."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.engine = hub.clipper
        self.library = self.engine.library
        self.cfg = self.engine.settings
        self.bridge = _Bridge()
        self.rows: dict[str, SourceRow] = {}
        self.current = None           # clip abierto en el editor
        self.info = {}                # probe del clip abierto
        self.tmp = tempfile.mkdtemp(prefix="clipper_")
        self.vods = []                # VODs de la lista de la pestaña VODs
        self.vod_job = None
        self.youtube = YouTube()
        self.queue = clip_export.ExportQueue(self.library, self.cfg, self.tmp, self.youtube, parent=self)
        self.queue.progress.connect(self._on_q_progress)
        self.queue.transcribed.connect(self._on_q_transcribed)
        self.queue.exported.connect(self._on_q_exported)
        self.queue.uploaded.connect(self._on_q_uploaded)
        self.queue.failed.connect(self._on_q_failed)
        self.queue.idle.connect(self._on_q_idle)
        self.engine.changed.connect(self._refresh_live)
        self.engine.log.connect(self._log)
        self.engine.clip_ready.connect(self._on_clip_ready)
        self._edit_timer = QTimer()
        self._edit_timer.setSingleShot(True)
        self._edit_timer.setInterval(600)
        self._edit_timer.timeout.connect(self._save_edit)
        self._preview_timer = QTimer()
        self._preview_timer.setSingleShot(True)
        self._preview_timer.setInterval(500)
        self._preview_timer.timeout.connect(self._render_preview)

    def _save(self):
        self.hub.schedule_settings_save()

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

    # ------------------------------------------------------------------
    # Clips (biblioteca)
    # ------------------------------------------------------------------
    def create_library_page(self):
        body, lay = ui.page_body()

        lib = ui.Panel("Clips", grow=True, actions=[
            ui.button("Abrir carpeta", "ghost", "small", on_click=lambda: open_path(self.library.folder)),
        ])
        self.cb_filter = QComboBox()
        self.cb_filter.currentIndexChanged.connect(self._fill_library)
        self.cb_order = QComboBox()
        self.cb_order.addItem("Más nuevos", "new")
        self.cb_order.addItem("Mejores", "best")
        self.cb_order.setToolTip("Mejores: los de pico de chat más fuerte primero")
        self.cb_order.currentIndexChanged.connect(self._fill_library)
        self.chk_fav = QCheckBox("Favoritos")
        self.chk_fav.toggled.connect(self._fill_library)
        self.lbl_count = ui.label("", "muted")
        lib.add(ui.inline(self.cb_filter, self.cb_order, self.chk_fav, self.lbl_count, stretch_end=True))
        self.grid = QListWidget()
        self.grid.setViewMode(QListView.IconMode)
        self.grid.setResizeMode(QListView.Adjust)
        self.grid.setMovement(QListView.Static)
        self.grid.setIconSize(THUMB)
        self.grid.setGridSize(QSize(THUMB.width() + 18, THUMB.height() + 48))
        self.grid.setWordWrap(True)
        self.grid.setUniformItemSizes(True)
        self.grid.setMinimumHeight(340)
        self.grid.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.grid.currentItemChanged.connect(lambda *_: self._show_clip())
        self.grid.itemSelectionChanged.connect(self._sync_batch)
        self.grid.itemDoubleClicked.connect(lambda *_: self._edit_selected())
        lib.add(self.grid, 1)
        self.chk_batch_upload = QCheckBox("Subir también a YouTube")
        self.chk_batch_upload.setChecked(bool((self.cfg.get("youtube") or {}).get("after_export")))
        self.chk_batch_upload.toggled.connect(lambda v: self._set_yt("after_export", bool(v)))
        self.btn_batch = ui.button("Exportar seleccionados", "primary", on_click=self._export_selected)
        self.btn_batch_cancel = ui.button("Cancelar", on_click=self.queue.cancel)
        self.btn_batch_cancel.hide()
        lib.add(ui.inline(self.btn_batch, self.btn_batch_cancel, self.chk_batch_upload))
        self.bar_batch = QProgressBar()
        self.bar_batch.setRange(0, 1000)
        self.bar_batch.setTextVisible(False)
        self.bar_batch.setFixedHeight(6)
        self.bar_batch.hide()
        lib.add(self.bar_batch)
        self.lbl_batch = ui.status_text()
        lib.add(self.lbl_batch)
        lib.add(ui.note("Ctrl o Shift + clic para elegir varios. Cada clip sale con lo que tenga editado; si "
                        "nunca lo abriste, con el formato por defecto, la cámara marcada de su canal y "
                        "subtítulos automáticos."))

        detail = ui.Panel("Detalle")
        self.lbl_clip = ui.label("Elegí un clip.", "muted", wrap=True)
        self.lbl_clip.setMinimumWidth(10)
        detail.add(self.lbl_clip)
        self.inp_title = QLineEdit()
        self.inp_title.setPlaceholderText("Nombre del clip")
        self.inp_title.editingFinished.connect(self._rename)
        self.chk_clip_fav = QCheckBox("Favorito")
        self.chk_clip_fav.toggled.connect(self._toggle_fav)
        form = ui.FormGrid()
        form.add_row("Nombre", self.inp_title)
        form.add_row("", self.chk_clip_fav)
        detail.add(form)
        self.btn_edit = ui.button("Editar", "primary", on_click=self._edit_selected)
        self.btn_play = ui.button("Ver", on_click=lambda: self.current_lib and open_path(
            self.library.file(self.current_lib)))
        self.btn_delete = ui.button("Borrar", "danger", on_click=self._delete_clip)
        detail.add(ui.button_row(self.btn_edit, self.btn_play, self.btn_delete))
        self.btn_lib_upload = ui.button("Subir a YouTube", size="small", on_click=self._upload_selected,
                                        tooltip="Sube la última exportación (si no hay, lo exporta antes)")
        self.btn_lib_youtube = ui.button("Ver en YouTube", "ghost", "small", on_click=self._open_youtube)
        detail.add(ui.button_row(self.btn_lib_upload, self.btn_lib_youtube))
        detail.add(ui.label("Chat durante el clip", "fieldLabel"))
        self.list_clip_chat = ui.log_list(170)
        detail.add(self.list_clip_chat)
        self.lbl_exports = ui.label("", "muted", wrap=True)
        detail.add(self.lbl_exports)

        lay.addLayout(ui.columns([lib], [detail], stretches=[3, 2]))
        self.current_lib = None
        self._fill_filter()
        self._fill_library()
        self._sync_batch()
        return body

    def _fill_filter(self):
        if not hasattr(self, "cb_filter"):
            return
        current = self.cb_filter.currentData()
        self.cb_filter.blockSignals(True)
        self.cb_filter.clear()
        self.cb_filter.addItem("Todos los canales", "")
        names = {}
        for c in self.library.clips:
            names.setdefault(c.get("source", ""), c.get("source_name") or c.get("source", ""))
        for sid, name in sorted(names.items(), key=lambda kv: kv[1].lower()):
            self.cb_filter.addItem(name, sid)
        self.cb_filter.setCurrentIndex(max(0, self.cb_filter.findData(current)))
        self.cb_filter.blockSignals(False)

    @staticmethod
    def clip_title(clip):
        return clip.get("title") or clip.get("name") or clip.get("id")

    def _fill_library(self):
        if not hasattr(self, "grid"):
            return
        keep = self.current_lib["id"] if self.current_lib else None
        chosen = {it.data(Qt.UserRole) for it in self.grid.selectedItems()}
        src = self.cb_filter.currentData() or ""
        favs = self.chk_fav.isChecked()
        self.grid.blockSignals(True)
        self.grid.clear()
        shown = 0
        for clip in self.library.sorted_clips(self.cb_order.currentData() or "new"):
            if (src and clip.get("source") != src) or (favs and not clip.get("favorite")):
                continue
            when = time.strftime("%d/%m %H:%M", time.localtime(clip.get("t") or clip.get("created") or 0))
            mark = "★ " if clip.get("favorite") else ""
            text = f"{mark}{clip.get('title') or clip.get('source_name', '')}\n{when} · {clip.get('duration', 0):.0f} s"
            item = QListWidgetItem(text)
            thumb = self.library.thumb(clip)
            if thumb and os.path.exists(thumb):
                item.setIcon(QIcon(QPixmap(thumb).scaled(THUMB, Qt.KeepAspectRatio, Qt.SmoothTransformation)))
            item.setData(Qt.UserRole, clip["id"])
            item.setToolTip(self.clip_title(clip))
            self.grid.addItem(item)
            if clip["id"] == keep:
                self.grid.setCurrentItem(item)
            shown += 1
        for i in range(self.grid.count()):         # la selección de varios no se pierde al refrescar
            if self.grid.item(i).data(Qt.UserRole) in chosen:
                self.grid.item(i).setSelected(True)
        self.grid.blockSignals(False)
        self._show_clip()                           # con las señales frenadas no se actualizó solo
        self._sync_batch()
        self.lbl_count.setText(f"{shown} clip(s)")

    def _selected_clip(self):
        item = self.grid.currentItem() if hasattr(self, "grid") else None
        return self.library.get(item.data(Qt.UserRole)) if item else None

    def _show_clip(self):
        clip = self._selected_clip()
        self.current_lib = clip
        for w in (self.btn_edit, self.btn_play, self.btn_delete, self.inp_title, self.chk_clip_fav,
                  self.btn_lib_upload):
            w.setEnabled(clip is not None)
        self.btn_lib_youtube.setVisible(bool(clip and clip.get("uploads")))
        self.list_clip_chat.clear()
        if not clip:
            self.lbl_clip.setText("Elegí un clip.")
            self.inp_title.clear()
            self.lbl_exports.setText("")
            return
        when = time.strftime("%d/%m/%Y %H:%M:%S", time.localtime(clip.get("t") or 0))
        why = ", ".join(REASON_NAMES.get(r, r) for r in clip.get("reasons", []))
        label = f" ({clip['label']})" if clip.get("label") else ""
        vod = ""
        if clip.get("vod"):
            at = int(clip["vod"].get("at", 0))
            vod = f"\nVOD «{clip['vod'].get('title', '')}», a las {at // 3600}:{at % 3600 // 60:02d}:{at % 60:02d}"
        self.lbl_clip.setText(f"{clip.get('source_name', '')} · {when} · {clip.get('duration', 0):.0f} s\n"
                              f"Motivo: {why}{label}{vod}")
        self.inp_title.setText(clip.get("title", ""))
        self.chk_clip_fav.blockSignals(True)
        self.chk_clip_fav.setChecked(bool(clip.get("favorite")))
        self.chk_clip_fav.blockSignals(False)
        for c in clip.get("chat", []):
            self.list_clip_chat.addItem(f"{clock(c.get('t', 0), tenths=False)}  {c.get('user')}: {c.get('text')}")
        exports = clip.get("exports") or []
        text = ("Exportado: " + ", ".join(render.LAYOUT_NAMES.get(e.get("kind"), e.get("kind")) for e in exports[:3])
                if exports else "Todavía no se exportó.")
        if clip.get("uploads"):
            text += f"\nEn YouTube: {video_url(clip['uploads'][0]['id'])}"
        self.lbl_exports.setText(text)

    def _rename(self):
        if self.current_lib:
            self.library.update(self.current_lib["id"], title=self.inp_title.text().strip())
            self._fill_library()

    def _toggle_fav(self, on):
        if self.current_lib:
            self.library.update(self.current_lib["id"], favorite=bool(on))
            self._fill_library()

    def _delete_clip(self):
        clip = self.current_lib
        if not clip:
            return
        if self.current and self.current["id"] == clip["id"]:
            self._close_editor_clip()
        self.library.remove(clip["id"])
        self.current_lib = None
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()

    def _edit_selected(self):
        clip = self.current_lib
        if not clip:
            return
        self.open_in_editor(clip["id"])
        tabs = self.hub.tool_pages["clipper"].tabs
        if tabs is not None:
            tabs.setCurrentIndex(3)

    # --- Exportar varios y subir ---
    def _checked_clips(self):
        if not hasattr(self, "grid"):
            return []
        ids = [it.data(Qt.UserRole) for it in self.grid.selectedItems()]
        return [c for c in (self.library.get(i) for i in ids) if c]

    def _sync_batch(self):
        if not hasattr(self, "btn_batch"):
            return
        n = len(self.grid.selectedItems())
        busy = self.queue.busy
        self.btn_batch.setText(f"Exportar {n} clips" if n > 1 else "Exportar seleccionado")
        self.btn_batch.setEnabled(n > 0)
        self.btn_batch_cancel.setVisible(busy)
        self.bar_batch.setVisible(busy)
        self.chk_batch_upload.setVisible(self.youtube.connected)

    def _export_selected(self):
        clips = self._checked_clips()
        if not clips:
            return
        if self.current and any(c["id"] == self.current["id"] for c in clips):
            self._save_edit()
        upload = self.youtube.connected and self.chk_batch_upload.isChecked()
        if upload and not self._rights_ok([c.get("source_name", "") for c in clips], "subir"):
            return
        self.queue.add(clips, upload=upload)
        ui.set_status_text(self.lbl_batch, "idle", "Exportando…")
        self._sync_batch()

    def _upload_selected(self):
        clip = self.current_lib
        if not clip:
            return
        if not self.youtube.connected:
            ui.set_status_text(self.lbl_batch, "warn", "Conectá tu cuenta de YouTube en Preferencias.")
            return
        if not self._rights_ok([clip.get("source_name", "")], "subir"):
            return
        has_export = any(os.path.exists(e.get("file", "")) for e in clip.get("exports") or [])
        self.queue.add([clip], upload=True, export=not has_export)
        self._sync_batch()

    def _open_youtube(self):
        clip = self.current_lib
        if clip and clip.get("uploads"):
            QDesktopServices.openUrl(QUrl(video_url(clip["uploads"][0]["id"])))

    @Slot(str, str, float)
    def _on_q_progress(self, cid, text, frac):
        n, total = self.queue.position()
        clip = self.library.get(cid)
        name = self.clip_title(clip) if clip else cid
        if hasattr(self, "bar_batch"):
            self.bar_batch.show()
            self.btn_batch_cancel.show()
            self.bar_batch.setValue(int(((n - 1) + frac) / max(1, total) * 1000))
            ui.set_status_text(self.lbl_batch, "idle", f"{n} de {total} · {name}: {text}")
        if self.current and self.current["id"] == cid and hasattr(self, "bar_export"):
            self.bar_export.show()
            self.bar_export.setValue(int(frac * 100))
            ui.set_status_text(self.lbl_export, "idle", text)
            self.btn_export.setEnabled(False)
            self.btn_upload.setEnabled(False)

    @Slot(str, object)
    def _on_q_transcribed(self, cid, words):
        clip = self.library.get(cid)
        if not clip:
            return
        edit = dict(clip.get("edit") or {})
        edit["words"] = words
        self.library.update(cid, edit=edit)
        if self.current and self.current["id"] == cid:
            self._loading = True
            self.txt_subs.setPlainText(subs.groups_text(subs.group_words(words)))
            self._loading = False
            self._subs_text_dirty = False
            self._sync_view()
            ui.set_status_text(self.lbl_subs, "ok" if words else "warn",
                               f"{len(words)} palabras." if words else "No se escuchó a nadie hablar.")

    @Slot(str, str, str)
    def _on_q_exported(self, cid, dest, layout):
        self.library.add_export(cid, dest, layout)
        size = os.path.getsize(dest) / 1e6 if os.path.exists(dest) else 0
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "ok", f"Listo: {os.path.basename(dest)} ({size:.1f} MB).")
        self._fill_library()

    @Slot(str, str, str)
    def _on_q_uploaded(self, cid, path, video_id):
        self.library.add_upload(cid, path, video_id)
        clip = self.library.get(cid)
        self._log(f"○ Subido a YouTube: {self.clip_title(clip) if clip else cid} — {video_url(video_id)}")
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "ok", f"Subido: {video_url(video_id)}")
        self._fill_library()

    @Slot(str, str)
    def _on_q_failed(self, cid, why):
        clip = self.library.get(cid)
        self._log(f"× {self.clip_title(clip) if clip else cid}: {why}")
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "error", why)
        self._last_error = why

    @Slot(int, int)
    def _on_q_idle(self, done, errors):
        if hasattr(self, "bar_batch"):
            self.bar_batch.hide()
            if errors:
                state = "warn" if errors < done else "error"
                last = getattr(self, "_last_error", "")
                ui.set_status_text(self.lbl_batch, state, f"Listo: {done - errors} de {done}. Último error: {last}")
            elif done:
                ui.set_status_text(self.lbl_batch, "ok", f"Listo: {done} clip(s). Están en la carpeta exportados."
                                   if done > 1 else "Listo. Está en la carpeta exportados.")
        if hasattr(self, "bar_export"):
            self.bar_export.hide()
            self.btn_export.setEnabled(self.current is not None)
            self.btn_upload.setEnabled(self.current is not None)
        self._sync_batch()


    def _on_clip_ready(self, _entry):
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()

    # ------------------------------------------------------------------
    # Editor
    # ------------------------------------------------------------------
    def create_editor_page(self):
        body, lay = ui.page_body()
        from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer

        self.cb_clip = QComboBox()
        self.cb_clip.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.cb_clip.activated.connect(lambda i: self.open_in_editor(self.cb_clip.itemData(i)))

        video = ui.Panel("Clip")
        video.add(self.cb_clip)
        self.seg_view = ui.Segmented((("result", "Cómo va a salir"), ("source", "Como se grabó")), "result")
        self.seg_view.changed.connect(lambda k: self.video.set_result(k == "result"))
        video.add(self.seg_view)
        self.video = VideoView()
        self.player = QMediaPlayer()
        self.audio = QAudioOutput()
        self.audio.setVolume(0.8)
        self.player.setAudioOutput(self.audio)
        self.player.setVideoOutput(self.video.sink)
        self.player.positionChanged.connect(self._on_position)
        self.player.mediaStatusChanged.connect(self._on_media_status)
        self.player.playbackStateChanged.connect(self._on_play_state)
        self.trim = TrimBar()
        self.trim.seek.connect(lambda t: self.player.setPosition(int(t * 1000)))
        self.trim.range_changed.connect(self._on_range)
        self.btn_play_pause = ui.button("Reproducir", on_click=self._toggle_play)
        # Los controles van arriba del video: abajo quedaban fuera de la vista con la ventana baja (U-22)
        video.add(ui.button_row(
            ui.button("−1 s", size="small", on_click=lambda: self._nudge(-1)),
            self.btn_play_pause,
            ui.button("+1 s", size="small", on_click=lambda: self._nudge(1)),
            ui.button("Entrada", size="small", on_click=lambda: self._set_mark("in"),
                      tooltip="La entrada del recorte pasa a donde está el cabezal"),
            ui.button("Salida", size="small", on_click=lambda: self._set_mark("out"),
                      tooltip="La salida del recorte pasa a donde está el cabezal"),
            ui.button("Ver recorte", size="small", on_click=self._play_range),
        ))
        video.add(self.video)
        video.add(self.trim)
        self.btn_cut = ui.button("Quitar un tramo desde acá", size="small", on_click=self._mark_cut,
                                 tooltip="Saca un pedazo del medio: marcá dónde empieza y después dónde termina")
        self.btn_uncut = ui.button("Deshacer los tramos quitados", "ghost", "small", on_click=self._clear_cuts)
        video.add(ui.button_row(self.btn_cut, self.btn_uncut))
        for keys, action in (("Space", self._toggle_play), ("Left", lambda: self._nudge(-1)),
                             ("Right", lambda: self._nudge(1)), ("Shift+Left", lambda: self._step(-1)),
                             ("Shift+Right", lambda: self._step(1)), ("I", lambda: self._set_mark("in")),
                             ("O", lambda: self._set_mark("out")), ("X", self._mark_cut)):
            shortcut = QShortcut(QKeySequence(keys), body)
            shortcut.setContext(Qt.WidgetWithChildrenShortcut)
            shortcut.activated.connect(lambda fn=action: self.current and fn())
        video.add(ui.note("Arrastrá las manijas bermellón para recortar. Las rayitas azules son mensajes del "
                          "chat. Los textos acá son aproximados: la vista previa de Exportar es la exacta. "
                          "Teclas: Espacio reproduce, ← → mueven 1 s (con Mayús, un cuadro), I y O marcan "
                          "entrada y salida, X quita un tramo."))

        # Formato
        fmt = ui.Panel("Formato")
        self.cb_layout = QComboBox()
        for key, text in render.LAYOUTS:
            self.cb_layout.addItem(text, key)
        self.cb_layout.currentIndexChanged.connect(self._on_layout)
        fmt.add(self.cb_layout)
        self.seg_region = ui.Segmented((("cam", "Marcar cámara"), ("game", "Marcar juego")), "cam")
        self.seg_region.changed.connect(self._on_region_mode)
        fmt.add(self.seg_region)
        self.picker = RegionPicker()
        self.picker.changed.connect(self._on_region)
        self.picker.mode_picked.connect(self._on_zone_picked)
        fmt.add(self.picker)
        self.btn_grab = ui.button("Usar el cuadro actual", "ghost", "small", on_click=lambda: self._grab_frame())
        self.btn_clear = ui.button("Borrar zona", "ghost", "small", on_click=self._clear_region)
        fmt.add(ui.button_row(self.btn_grab, self.btn_clear))
        self.lbl_zones = ui.note("")
        fmt.add(self.lbl_zones)

        # Textos
        texts = ui.Panel("Textos")
        self.inp_vtitle = QLineEdit()
        self.inp_vtitle.setPlaceholderText("Título arriba (opcional)")
        self.inp_vtitle.textChanged.connect(lambda *_: self._changed_edit(preview=True))
        self.chk_subs = QCheckBox("Subtítulos automáticos")
        self.chk_subs.toggled.connect(lambda *_: self._changed_edit(preview=True))
        self.cb_style = QComboBox()
        for key, text in subs.STYLES:
            self.cb_style.addItem(text, key)
        self.cb_style.currentIndexChanged.connect(lambda *_: self._changed_edit(preview=True))
        self.chk_upper = QCheckBox("En mayúsculas")
        self.chk_upper.toggled.connect(lambda *_: self._changed_edit(preview=True))
        ed = self.cfg.setdefault("editor", {})
        self.cb_lang = QComboBox()
        for key, text in subs.LANGUAGES:
            self.cb_lang.addItem(text, key)
        self.cb_lang.setCurrentIndex(max(0, self.cb_lang.findData(ed.get("language", ""))))
        self.cb_lang.currentIndexChanged.connect(
            lambda *_: (ed.__setitem__("language", self.cb_lang.currentData()), self._save()))
        self.cb_model = QComboBox()
        for key, text in subs.MODELS:
            self.cb_model.addItem(text, key)
        self.cb_model.setCurrentIndex(max(0, self.cb_model.findData(ed.get("model", "small"))))
        self.cb_model.currentIndexChanged.connect(
            lambda *_: (ed.__setitem__("model", self.cb_model.currentData()), self._save()))
        form = ui.FormGrid()
        form.add_row("Título", self.inp_vtitle)
        form.add_row("", self.chk_subs)
        form.add_row("Estilo", self.cb_style)
        form.add_row("", self.chk_upper)
        self.text_sliders = {}
        for key, name, low, high in (("sub_size", "Tamaño", 60, 180), ("sub_pos", "Altura", 2, 90),
                                     ("title_size", "Tamaño del título", 60, 180),
                                     ("title_pos", "Altura del título", 10, 100)):
            sld = QSlider(Qt.Horizontal)
            sld.setRange(low, high)
            sld.valueChanged.connect(lambda _v, k=key: self._on_text_slider(k))
            self.text_sliders[key] = sld
            form.add_row(name, sld)
        form.add_row("", ui.button("Tamaños y alturas normales", "ghost", "small", on_click=self._reset_texts))
        form.add_row("Idioma", self.cb_lang)
        form.add_row("Modelo", self.cb_model)
        texts.add(form)
        self.btn_transcribe = ui.button("Transcribir", on_click=self._transcribe)
        self.btn_install = ui.button("Instalar subtítulos", on_click=self._install_whisper)
        texts.add(ui.button_row(self.btn_transcribe, self.btn_install))
        self.lbl_subs = ui.status_text()
        texts.add(self.lbl_subs)
        self.txt_subs = QPlainTextEdit()
        self.txt_subs.setPlaceholderText("Acá aparece lo que se dijo, una línea por subtítulo. Podés corregirlo.")
        self.txt_subs.setFixedHeight(120)
        self.txt_subs.textChanged.connect(lambda: self._changed_edit(preview=True, text=True))
        texts.add(self.txt_subs)

        # Exportar
        export = ui.Panel("Exportar")
        self.lbl_preview = QLabel()
        self.lbl_preview.setObjectName("clipPreview")
        self.lbl_preview.setAlignment(Qt.AlignCenter)
        self.lbl_preview.setMinimumHeight(370)
        self.lbl_preview.setText("Vista previa")
        export.add(self.lbl_preview)
        self.cb_equality = QComboBox()
        self.cb_equality.addItem("Alta", "alta")
        self.cb_equality.addItem("Media (archivo más chico)", "media")
        self.cb_equality.setCurrentIndex(max(0, self.cb_equality.findData(
            (self.cfg.get("editor") or {}).get("quality", "alta"))))
        self.cb_equality.currentIndexChanged.connect(
            lambda *_: (self.cfg["editor"].__setitem__("quality", self.cb_equality.currentData()), self._save()))
        form = ui.FormGrid()
        form.add_row("Calidad", self.cb_equality)
        self.chk_norm = QCheckBox("Volumen parejo")
        self.chk_norm.setToolTip("Lleva el sonido al nivel que usan TikTok y YouTube: ni muy bajo ni saturado")
        self.chk_norm.setChecked(bool(ed.get("norm", True)))
        self.chk_norm.toggled.connect(lambda v: (ed.__setitem__("norm", bool(v)), self._save()))
        self.chk_fade = QCheckBox("El sonido entra y sale suave")
        self.chk_fade.setChecked(bool(ed.get("fade", False)))
        self.chk_fade.toggled.connect(lambda v: (ed.__setitem__("fade", bool(v)), self._save()))
        form.add_row("", self.chk_norm)
        form.add_row("", self.chk_fade)
        export.add(form)
        self.btn_export = ui.button("Exportar", "primary", on_click=self._export_clip)
        self.btn_upload = ui.button("Subir a YouTube", on_click=lambda: self._export_clip(upload=True),
                                    tooltip="Exporta y sube a la cuenta conectada en Preferencias")
        self.btn_open_export = ui.button("Abrir carpeta", "ghost", on_click=lambda: open_path(
            self.library.exports_dir()))
        export.add(ui.button_row(self.btn_export, self.btn_upload, self.btn_open_export))
        self.bar_export = QProgressBar()
        self.bar_export.setRange(0, 100)
        self.bar_export.setTextVisible(False)
        self.bar_export.setFixedHeight(6)
        self.bar_export.hide()
        export.add(self.bar_export)
        self.lbl_export = ui.status_text()
        export.add(self.lbl_export)

        lay.addLayout(ui.columns([video], [export], stretches=[3, 2]))
        lay.addLayout(ui.columns([fmt], [texts], stretches=[1, 1]))
        self._fill_editor_combo()
        self._load_editor_defaults()
        self._sync_zones()
        self._sync_whisper()
        self._set_editor_enabled(False)
        if self.library.clips:
            self.open_in_editor(self.library.clips[0]["id"])
        return body

    def _set_editor_enabled(self, on):
        for w in (self.trim, self.btn_play_pause, self.cb_layout, self.seg_region, self.picker, self.inp_vtitle,
                  self.chk_subs, self.cb_style, self.chk_upper, self.btn_transcribe, self.txt_subs,
                  self.btn_export, self.btn_upload, self.cb_lang, self.cb_model, self.seg_view, self.btn_cut,
                  self.btn_uncut,
                  *self.text_sliders.values()):
            w.setEnabled(on)
        self.btn_upload.setVisible(self.youtube.connected)

    def _load_editor_defaults(self):
        ed = self.cfg.get("editor") or {}
        self.cb_layout.setCurrentIndex(max(0, self.cb_layout.findData(ed.get("layout", "cam_top"))))
        self.cb_style.setCurrentIndex(max(0, self.cb_style.findData(ed.get("style", "karaoke"))))
        self.chk_subs.setChecked(bool(ed.get("subs", True)))
        self.chk_upper.setChecked(bool(ed.get("upper", False)))

    def _fill_editor_combo(self):
        if not hasattr(self, "cb_clip"):
            return
        self.cb_clip.blockSignals(True)
        self.cb_clip.clear()
        for clip in self.library.clips:
            when = time.strftime("%d/%m %H:%M", time.localtime(clip.get("t") or 0))
            self.cb_clip.addItem(f"{self.clip_title(clip)}  ({when})", clip["id"])
        if self.current:
            self.cb_clip.setCurrentIndex(max(0, self.cb_clip.findData(self.current["id"])))
        else:
            self.cb_clip.setCurrentIndex(-1)
            self.cb_clip.setPlaceholderText("Elegí un clip para editar")
        self.cb_clip.blockSignals(False)

    def _regions_for(self, clip):
        regions = (self.cfg.get("regions") or {}).get(clip.get("source", ""), {})
        edit = clip.get("edit") or {}
        return [edit.get(k, regions.get(k)) for k in ("cam", "game", "crop")]

    def open_in_editor(self, clip_id):
        clip = self.library.get(clip_id)
        if not clip or not hasattr(self, "player"):
            return
        self._save_edit()
        self.current = clip
        path = self.library.file(clip)
        self.info = render.probe(path) or {}
        dur = float(self.info.get("duration") or clip.get("duration") or 0)
        edit = clip.get("edit") or {}
        self._loading = True
        self.trim.set_clip(dur, float(edit.get("in", 0)), float(edit.get("out", dur) or dur),
                           [c.get("t", 0) for c in clip.get("chat", [])])
        self._cut_from = None
        self._sync_cuts(edit.get("cuts") or [])
        if edit.get("layout"):
            self.cb_layout.setCurrentIndex(max(0, self.cb_layout.findData(edit["layout"])))
        else:
            self._load_editor_defaults()
        self.inp_vtitle.setText(edit.get("title", ""))
        if "subs" in edit:
            self.chk_subs.setChecked(bool(edit["subs"]))
        self.picker.set_regions(*self._regions_for(clip))
        self._load_text_sliders(edit)
        self._sync_zones()
        words = edit.get("words")
        if edit.get("subs_text") is not None:
            self.txt_subs.setPlainText(edit["subs_text"])
        elif words:
            self.txt_subs.setPlainText(subs.groups_text(subs.group_words(words)))
        else:
            self.txt_subs.clear()
        ui.set_status_text(self.lbl_subs, "ok" if words else "idle",
                           "Transcripto." if words else "Sin transcribir.")
        self._loading = False
        self._sync_view()
        self._fresh_source = True
        self.player.setSource(QUrl.fromLocalFile(path))
        self.player.setPosition(int(float(edit.get("in", 0)) * 1000))
        self._fill_editor_combo()
        self._set_editor_enabled(True)
        self._sync_whisper()
        ui.set_status_text(self.lbl_export, "idle", "")
        self._grab_frame(at=float(edit.get("in", 0)) + min(3.0, dur / 2))

    def _close_editor_clip(self):
        self.player.stop()
        self.player.setSource(QUrl())
        self.video.clear()
        self.current = None
        self.picker.set_image(QPixmap())
        self.lbl_preview.setPixmap(QPixmap())
        self.lbl_preview.setText("Vista previa")
        self._set_editor_enabled(False)

    # --- Reproducción ---
    def _toggle_play(self):
        from PySide6.QtMultimedia import QMediaPlayer
        if self.player.playbackState() == QMediaPlayer.PlayingState:
            self.player.pause()
        else:
            self._stop_at = None
            self.player.play()

    def _play_range(self):
        self._stop_at = self.trim.out_t
        self.player.setPosition(int(self.trim.in_t * 1000))
        self.player.play()

    def _on_media_status(self, status):
        from PySide6.QtMultimedia import QMediaPlayer
        if status == QMediaPlayer.LoadedMedia and getattr(self, "_fresh_source", False):
            self._fresh_source = False
            self.player.pause()     # muestra el primer cuadro sin reproducir

    def _on_play_state(self, state):
        from PySide6.QtMultimedia import QMediaPlayer
        self.btn_play_pause.setText("Pausa" if state == QMediaPlayer.PlayingState else "Reproducir")

    def _on_position(self, ms):
        t = ms / 1000
        self.trim.set_pos(t)
        self.video.set_time(t)
        from PySide6.QtMultimedia import QMediaPlayer
        if self.player.playbackState() == QMediaPlayer.PlayingState:
            for a, b in self.trim.cuts:         # al reproducir, los tramos quitados se saltan
                if a <= t < b - 0.05:
                    self.player.setPosition(int(b * 1000))
                    break
        stop = getattr(self, "_stop_at", None)
        if stop is not None and t >= stop:
            self._stop_at = None
            self.player.pause()

    def _nudge(self, secs):
        self.player.setPosition(max(0, int(self.player.position() + secs * 1000)))

    def _step(self, frames):
        self.player.pause()
        self._nudge(frames / (self.info.get("fps") or 30))

    # --- Quitar tramos del medio ---
    def _sync_cuts(self, cuts):
        self.trim.set_cuts(cuts, getattr(self, "_cut_from", None))
        marking = getattr(self, "_cut_from", None) is not None
        self.btn_cut.setText("…hasta acá" if marking else "Quitar un tramo desde acá")
        self.btn_uncut.setVisible(bool(self.trim.cuts) or marking)

    def _mark_cut(self):
        """Primer toque: dónde empieza el tramo a quitar. Segundo: dónde termina."""
        t = self.player.position() / 1000
        if self._cut_from is None:
            self._cut_from = t
            self._sync_cuts(self.trim.cuts)
            return
        a, b = sorted((self._cut_from, t))
        self._cut_from = None
        cuts = render.clean_cuts(list(self.trim.cuts) + [(round(a, 2), round(b, 2))], self.trim.in_t, self.trim.out_t)
        self._sync_cuts(cuts)
        self._changed_edit(preview=True)

    def _clear_cuts(self):
        self._cut_from = None
        self._sync_cuts([])
        self._changed_edit(preview=True)

    def _set_mark(self, which):
        t = self.player.position() / 1000
        if which == "in":
            self.trim.set_range(min(t, self.trim.out_t - 1), self.trim.out_t)
        else:
            self.trim.set_range(self.trim.in_t, max(t, self.trim.in_t + 1))
        self._on_range(self.trim.in_t, self.trim.out_t)

    def _on_range(self, _a, _b):
        self._changed_edit(preview=True)

    # --- Zonas (cámara y juego) ---
    ZONE_NOTES = {
        "cam_top": "Arrastrá sobre el cuadro para marcar la cámara (va arriba) y el juego (va abajo, acercado "
                   "a lo que marques). Lo oscurecido queda afuera del video.",
        "crop": "Arrastrá sobre el cuadro para marcar lo que querés que se vea: el video se acerca a esa "
                "zona. Sin zona, sale el centro. Lo oscurecido queda afuera del video.",
        "blur": "Este formato muestra el video entero: no usa zonas.",
        "original": "Este formato muestra el video entero: no usa zonas.",
    }

    def _on_layout(self, *_):
        self._sync_zones()
        self._changed_edit(preview=True)

    def _sync_zones(self):
        """Solo se marcan las zonas que usa el formato elegido: cámara y juego, el recorte o ninguna."""
        layout = self.cb_layout.currentData()
        kinds = {"cam_top": ("cam", "game"), "crop": ("crop",)}.get(layout, ())
        self.picker.set_kinds(kinds, getattr(self, "_zone_mode", "cam"))
        self.seg_region.setVisible(len(kinds) > 1)
        self.btn_grab.setVisible(bool(kinds))
        self.btn_clear.setVisible(bool(kinds))
        note = self.ZONE_NOTES.get(layout, "")
        if kinds:
            note += " Quedan guardadas para los próximos clips del mismo canal."
        self.lbl_zones.setText(f"※ {note}")
        self._sync_outline()

    def _sync_outline(self):
        """Marca en el cuadro la parte que de verdad entra en el video (la zona, llevada a su proporción)."""
        w, h = self.info.get("width"), self.info.get("height")
        layout, cam, game, crop = self._layout_args()
        area = render.main_crop(layout, w, h, cam, game, crop) if w and h else None
        self.picker.set_outline([area[0] / w, area[1] / h, area[2] / w, area[3] / h] if area else None)
        self._sync_sub_default()
        self._sync_view()

    def _on_zone_picked(self, kind):
        """Se agarró sobre el cuadro la otra zona: pasa a ser la que se está marcando."""
        self._zone_mode = kind
        self.seg_region.set_current(kind)

    # --- Tamaño y altura de los textos ---
    def _vertical_out(self):
        return self._layout_args()[0] != "original"

    def _load_text_sliders(self, edit):
        """Lo guardado en el clip o, si no, lo de por defecto. La altura de los subtítulos sin tocar
        (None) sigue a la normal del formato."""
        ed = self.cfg.get("editor") or {}
        get = lambda k: edit.get(k, ed.get(k))
        self._sub_pos_set = get("sub_pos") is not None
        loading, self._loading = getattr(self, "_loading", False), True
        self.text_sliders["sub_size"].setValue(int(get("sub_size") or 100))
        self.text_sliders["title_size"].setValue(int(get("title_size") or 100))
        title_pos = get("title_pos")
        self.text_sliders["title_pos"].setValue(100 - int(subs.TITLE_POS if title_pos is None else title_pos))
        if self._sub_pos_set:
            self.text_sliders["sub_pos"].setValue(int(get("sub_pos")))
        self._loading = loading
        self._sync_sub_default()

    def _sync_sub_default(self):
        if getattr(self, "_sub_pos_set", False) or not hasattr(self, "text_sliders"):
            return
        loading, self._loading = getattr(self, "_loading", False), True
        self.text_sliders["sub_pos"].setValue(subs.SUB_POS[self._vertical_out()])
        self._loading = loading

    def _on_text_slider(self, key):
        if getattr(self, "_loading", False):
            return
        if key == "sub_pos":
            self._sub_pos_set = True
        self._changed_edit(preview=True)

    def _reset_texts(self):
        self._load_text_sliders({k: None for k in subs.TEXT_KEYS} | {"sub_size": 100, "title_size": 100})
        self._changed_edit(preview=True)

    def _text_opts(self):
        s = self.text_sliders
        return {"sub_size": s["sub_size"].value(), "title_size": s["title_size"].value(),
                "sub_pos": s["sub_pos"].value() if getattr(self, "_sub_pos_set", False) else None,
                "title_pos": 100 - s["title_pos"].value()}      # el deslizador sube hacia la derecha

    def _groups(self):
        """Los subtítulos del clip abierto (con lo corregido a mano), o [] si no van."""
        edit = (self.current or {}).get("edit") or {}
        words = edit.get("words")
        if not (self.current and self.chk_subs.isChecked() and words):
            return []
        groups = subs.group_words(words)
        typed = self.txt_subs.toPlainText()
        if edit.get("subs_text") is not None or typed.strip():
            groups = subs.apply_text(groups, typed)
        return groups

    def _sync_view(self):
        """Pasa al reproductor lo que hace falta para mostrar en vivo cómo va a salir el video."""
        if not hasattr(self, "txt_subs"):
            return
        self.video.set_layout(*self._layout_args())
        self.video.set_texts(self._groups(), self.inp_vtitle.text().strip(), self.cb_style.currentData(),
                             self.chk_upper.isChecked(), self._text_opts())

    def _on_region_mode(self, mode):
        self._zone_mode = mode
        self.picker.mode = mode
        self.picker.update()

    def _on_region(self, kind, rect):
        if not self.current:
            return
        regions = self.cfg.setdefault("regions", {}).setdefault(self.current.get("source", ""), {})
        regions[kind] = rect
        edit = dict(self.current.get("edit") or {})
        edit[kind] = rect
        self.current["edit"] = edit
        self._save()
        self._sync_outline()
        self._changed_edit(preview=True)

    def _clear_region(self):
        if not self.current or not self.picker.mode:
            return
        kind = self.picker.mode
        self.picker.regions[kind] = None
        self.picker.update()
        (self.cfg.setdefault("regions", {}).setdefault(self.current.get("source", ""), {})).pop(kind, None)
        edit = dict(self.current.get("edit") or {})
        edit[kind] = None
        self.current["edit"] = edit
        self._save()
        self._sync_outline()
        self._changed_edit(preview=True)

    def _grab_frame(self, at=None):
        if not self.current:
            return
        src = self.library.file(self.current)
        at = self.player.position() / 1000 if at is None else at
        dest = os.path.join(self.tmp, "frame.png")
        clip_id = self.current["id"]

        def done(ok):
            if ok is True and self.current and self.current["id"] == clip_id:
                self.picker.set_image(QPixmap(dest))
                self._preview_timer.start()
        self.bridge.run(lambda: render.frame_png(src, dest, at), done)

    # --- Guardar lo editado ---
    def _changed_edit(self, preview=False, text=False):
        if getattr(self, "_loading", False) or not self.current:
            return
        if text:
            self._subs_text_dirty = True
        self._sync_view()
        self._edit_timer.start()
        if preview:
            self._preview_timer.start()

    def _current_edit(self):
        edit = dict(self.current.get("edit") or {})
        edit.update({"in": round(self.trim.in_t, 2), "out": round(self.trim.out_t, 2),
                     "layout": self.cb_layout.currentData(), "title": self.inp_vtitle.text().strip(),
                     "subs": self.chk_subs.isChecked()})
        edit.update({k: self.picker.regions.get(k) for k in ("cam", "game", "crop")})
        edit.update(self._text_opts())
        edit["cuts"] = [list(c) for c in self.trim.cuts]
        if getattr(self, "_subs_text_dirty", False):
            edit["subs_text"] = self.txt_subs.toPlainText()
        return edit

    def _save_edit(self):
        self._edit_timer.stop()
        if not self.current or not hasattr(self, "trim"):
            return
        edit = self._current_edit()
        self._subs_text_dirty = False
        self.library.update(self.current["id"], edit=edit)
        ed = self.cfg.setdefault("editor", {})
        ed.update({"layout": edit["layout"], "subs": edit["subs"], "style": self.cb_style.currentData(),
                   "upper": self.chk_upper.isChecked()})
        ed.update(self._text_opts())
        self._save()

    # --- Textos y vista previa ---
    def _ass(self, start, end, w, h):
        """Escribe el .ass del tramo [start, end] y devuelve su nombre (None si no hay textos)."""
        edit = self._current_edit()
        typed = self.txt_subs.toPlainText()
        text = typed if edit.get("subs_text") is not None or typed.strip() else None
        return clip_export.write_ass(edit, start, end, w, h, self.tmp, self.cb_style.currentData(),
                                     self.chk_upper.isChecked(), text=text, opts=self._text_opts())

    def _layout_args(self):
        layout = self.cb_layout.currentData()
        cam, game, crop = (self.picker.regions.get(k) for k in ("cam", "game", "crop"))
        if layout == "cam_top" and not cam:
            layout, crop = "crop", None     # sin cámara marcada no hay qué poner arriba: se ve el juego
        return layout, cam, game, crop

    def _render_preview(self):
        if not self.current or not self.info.get("width"):
            return
        src = self.library.file(self.current)
        layout, cam, game, crop = self._layout_args()
        w, h = self.info["width"], self.info["height"]
        ow, oh = render.output_size(layout, w, h)
        at = min(max(self.player.position() / 1000, self.trim.in_t), self.trim.out_t)
        ass = self._ass(at, at + 5, ow, oh)
        dest = os.path.join(self.tmp, "preview.png")
        width = 200 if oh > ow else 330

        wanted = self.cb_layout.currentData()

        def done(result):
            ok = isinstance(result, tuple) and result[0]
            if ok and self.current:
                self.lbl_preview.setPixmap(QPixmap(dest))
            elif self.current:
                self.lbl_preview.setText("No se pudo armar la vista previa")
            if self.current and not self.queue.busy:
                if wanted == "cam_top" and layout != "cam_top":
                    ui.set_status_text(self.lbl_export, "warn", "Marcá la cámara sobre el cuadro: mientras "
                                                                "tanto se usa el recorte del centro.")
                elif self.lbl_export.property("state") == "warn":
                    ui.set_status_text(self.lbl_export, "idle", "")
        self.bridge.run(lambda: render.preview_frame(src, dest, at, layout, w, h, cam, game, ass,
                                                     cwd=self.tmp, width=width, crop=crop), done)

    # --- Subtítulos ---
    def _sync_whisper(self):
        if not hasattr(self, "btn_install"):
            return
        ok = subs.available()
        self.btn_install.setVisible(not ok)
        self.btn_transcribe.setVisible(ok)
        if not ok:
            ui.set_status_text(self.lbl_subs, "warn",
                               "Para los subtítulos automáticos falta instalar faster-whisper (una vez).")

    def _install_whisper(self):
        self.btn_install.setEnabled(False)
        ui.set_status_text(self.lbl_subs, "idle", "Instalando faster-whisper… (puede tardar unos minutos)")
        proc = QProcess()
        self._pip = proc
        proc.setProgram(sys.executable.replace("pythonw.exe", "python.exe"))
        proc.setArguments(["-m", "pip", "install", *PIP_USER, "faster-whisper"])

        def finished(code, _status):
            self.btn_install.setEnabled(True)
            if code == 0:
                import importlib
                importlib.invalidate_caches()
                ui.set_status_text(self.lbl_subs, "ok", "Listo. La primera transcripción baja el modelo (~500 MB).")
            else:
                err = bytes(proc.readAllStandardError()).decode("utf-8", "replace").strip().splitlines()
                ui.set_status_text(self.lbl_subs, "error", "No se pudo instalar: " + (err[-1] if err else str(code)))
            self._sync_whisper()
        proc.finished.connect(finished)
        proc.start()

    def _transcribe(self):
        if not self.current:
            return
        clip = self.current
        path = self.library.file(clip)
        model = (self.cfg.get("editor") or {}).get("model", "small")
        language = (self.cfg.get("editor") or {}).get("language", "")
        self.btn_transcribe.setEnabled(False)
        ui.set_status_text(self.lbl_subs, "idle", "Transcribiendo… (la primera vez baja el modelo)")
        started = time.time()

        def done(result):
            self.btn_transcribe.setEnabled(True)
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_subs, "error", f"No se pudo transcribir: {result}")
                return
            edit = dict(clip.get("edit") or {})
            edit["words"] = result
            edit.pop("subs_text", None)
            self.library.update(clip["id"], edit=edit)
            if self.current and self.current["id"] == clip["id"]:
                self._loading = True
                self.txt_subs.setPlainText(subs.groups_text(subs.group_words(result)))
                self._loading = False
                self._subs_text_dirty = False
                self._sync_view()
                n = len(result)
                ui.set_status_text(self.lbl_subs, "ok" if n else "warn",
                                   f"{n} palabras en {time.time() - started:.0f} s." if n
                                   else "No se escuchó a nadie hablar.")
                self._preview_timer.start()
        self.bridge.run(lambda: subs.transcribe(path, model, language), done)

    # --- Exportar ---
    def _export_clip(self, upload=False):
        """Exporta el clip abierto (y lo sube, si se pide) por la misma cola que la pestaña Clips."""
        if not self.current:
            return
        self._save_edit()
        if self.current["id"] in self.queue.pending() or self.queue.current == self.current["id"]:
            return
        if not self.info.get("width"):
            ui.set_status_text(self.lbl_export, "error", "No se pudo leer el video del clip.")
            return
        if upload and not self.youtube.connected:
            ui.set_status_text(self.lbl_export, "warn", "Conectá tu cuenta de YouTube en Preferencias.")
            return
        if upload and not self._rights_ok([self.current.get("source_name", "")], "subir"):
            return
        self.btn_export.setEnabled(False)
        self.btn_upload.setEnabled(False)
        busy = self.queue.busy
        self.queue.add([self.current], upload=upload)
        ui.set_status_text(self.lbl_export, "idle", "En cola: primero terminan los otros clips." if busy
                           else "Exportando…")
        self._sync_batch()

    # ------------------------------------------------------------------
    # Preferencias
    # ------------------------------------------------------------------
    def create_settings_page(self):
        body, lay = ui.page_body()

        det = ui.Panel("Cuándo cortar")
        self.chk_auto = QCheckBox("Cortar solo cuando explota el chat")
        self.chk_auto.setChecked(bool(self.cfg.get("auto", True)))
        self.chk_auto.toggled.connect(lambda v: self._set("auto", bool(v)))
        self.chk_voice = QCheckBox("Y con los picos en la voz")
        self.chk_voice.setChecked(bool(self.cfg.get("voice", True)))
        self.chk_voice.toggled.connect(lambda v: self._set("voice", bool(v)))
        self.seg_sens = ui.Segmented(SENSITIVITY_NAMES, self.cfg.get("sensitivity", "normal"))
        self.seg_sens.changed.connect(lambda k: self._set("sensitivity", k))
        form = ui.FormGrid()
        form.add_row("", self.chk_auto)
        form.add_row("", self.chk_voice, hint="Gritos y carcajadas: el stream suena mucho más fuerte que lo "
                                               "normal en las frecuencias de la voz. Canales de Kick y VODs.")
        form.add_row("Sensibilidad", self.seg_sens,
                     hint="Alta corta más seguido (y algunos clips van a ser flojos); baja, solo lo muy fuerte.")
        form.add_row("Largo", self._spin("duration", 15, 120, " s"))
        form.add_row("Después", self._spin("after", 2, 40, " s"),
                     hint="El resto del clip es lo que pasó antes (lo que provocó la reacción).")
        form.add_row("Entre dos picos", self._spin("cooldown", 10, 600, " s"),
                     hint="Espera mínima para cortar otro pico de chat del mismo canal.")
        det.add(form)

        vid = ui.Panel("Video y carpeta")
        self.cb_def_quality = QComboBox()
        for key, text in QUALITIES:
            self.cb_def_quality.addItem(text, key)
        self.cb_def_quality.setCurrentIndex(max(0, self.cb_def_quality.findData(self.cfg.get("quality", "best"))))
        self.cb_def_quality.currentIndexChanged.connect(lambda *_: self._set("quality",
                                                                              self.cb_def_quality.currentData()))
        self.lbl_folder = ui.CopyField(self.library.folder)
        form = ui.FormGrid()
        form.add_row("Calidad", self.cb_def_quality, hint="Para los canales que sumes de ahora en más.")
        form.add_row("Hacia atrás", self._spin("buffer", 60, 600, " s"),
                     hint="Cuánto del stream se guarda para poder cortar. Tiene que ser más que el largo del clip.")
        form.add_row("Carpeta", self.lbl_folder)
        form.add_row("Borrar viejos", self._spin("keep_days", 0, 365, " días"),
                     hint="Los clips de más días se borran solos, salvo favoritos y exportados. 0 = nunca.")
        vid.add(form)
        vid.add(ui.button_row(
            ui.button("Cambiar carpeta", on_click=self._pick_folder),
            ui.button("Abrir", "ghost", on_click=lambda: open_path(self.library.folder)),
        ))
        encs = [render.ENCODER_NAMES.get(e, e) for e in render.encoders()] if render.ffmpeg_bin() else []
        if render.ffmpeg_bin():
            vid.add(ui.note(f"Para exportar se usa {encs[0]}" + (f" (si falla, {encs[-1]})." if len(encs) > 1 else ".")))
        else:
            vid.add(ui.note("Falta ffmpeg: sin él no se puede cortar ni exportar. Instalalo con "
                            "«winget install Gyan.FFmpeg» y reabrí la app."))

        own_cfg = self.cfg.setdefault("own", {})
        own = ui.Panel("Mi stream", actions=[self.hub.status_badge("obs")])
        self.chk_own = QCheckBox("Clipear mi stream")
        self.chk_own.setChecked(bool(own_cfg.get("enabled")))
        self.chk_own.toggled.connect(lambda v: self.engine.set_own(self.hub.obs_controller, bool(v)))
        self.cb_perm = QComboBox()
        for key, text in PERMISSIONS:
            self.cb_perm.addItem(text, key)
        self.cb_perm.setCurrentIndex(max(0, self.cb_perm.findData(own_cfg.get("permission", "mods"))))
        self.cb_perm.currentIndexChanged.connect(lambda *_: self._set_own("permission", self.cb_perm.currentData()))
        self.inp_cmd = QLineEdit(own_cfg.get("command", "!clip"))
        self.inp_cmd.editingFinished.connect(lambda: self._set_own("command", self.inp_cmd.text().strip() or "!clip"))
        checks = []
        for key, text in (("alerts", "Regalos y donaciones"), ("raid", "Raids"),
                          ("chaos", "Efectos del Chaos Mod"),
                          ("delete_replay", "Borrar el replay de OBS")):
            chk = QCheckBox(text)
            chk.setChecked(bool(own_cfg.get(key, key != "chaos")))
            chk.toggled.connect(lambda v, k=key: self._set_own(k, bool(v)))
            checks.append(chk)
        form = ui.FormGrid()
        form.add_row("", self.chk_own, hint="Con el replay buffer de OBS.")
        form.add_row("Retraso", self._spin_own("delay", 0, 30, " s"),
                     hint="Lo que tarda tu stream en llegar a la gente: el clip se corre eso hacia atrás "
                          "cuando lo marca el chat.")
        form.add_row("Comando", self.inp_cmd)
        form.add_row("Pueden usarlo", self.cb_perm)
        form.add_row("Espera", self._spin_own("cooldown", 5, 600, " s"), hint="Entre dos usos del comando.")
        form.add_row("Regalos desde", self._spin_own("min_gift", 1, 500, " subs"),
                     hint="También vale para los canales que vigilás.")
        form.add_row("Donación desde", self._spin_own("min_donation", 0, 100000, ""),
                     hint="0 = las donaciones no cortan.")
        form.add_row("Cortan", ui.column(*checks, stretch_end=False, spacing=6), align_top=True)
        own.add(form)
        self.lbl_obs = ui.status_text()
        own.add(ui.button_row(ui.button("Encender replay buffer", on_click=self._start_replay)))
        own.add(self.lbl_obs)
        own.add(ui.note("En OBS: Ajustes → Salida → Búfer de repetición, activarlo con un tiempo de 2 minutos o más. "
                        "La conexión con OBS es la del Control Deck."))

        lay.addLayout(ui.columns([det, vid], [own, self._youtube_panel()], stretches=[1, 1]))
        return body

    def _youtube_panel(self):
        yt_cfg = self.cfg.setdefault("youtube", {})
        yt = ui.Panel("YouTube")
        self.lbl_yt = ui.label("", "muted", wrap=True)
        self.lbl_yt.setMinimumWidth(10)
        yt.add(self.lbl_yt)
        self.btn_yt_file = ui.button("Elegir credenciales", on_click=self._pick_yt_client)
        self.btn_yt_connect = ui.button("Conectar", "primary", on_click=self._connect_youtube)
        self.btn_yt_disconnect = ui.button("Desconectar", "ghost", on_click=self._disconnect_youtube)
        yt.add(ui.button_row(self.btn_yt_file, self.btn_yt_connect, self.btn_yt_disconnect))
        self.lbl_yt_status = ui.status_text()
        yt.add(self.lbl_yt_status)
        self.cb_privacy = QComboBox()
        for key, text in PRIVACY:
            self.cb_privacy.addItem(text, key)
        self.cb_privacy.setCurrentIndex(max(0, self.cb_privacy.findData(yt_cfg.get("privacy", "private"))))
        self.cb_privacy.currentIndexChanged.connect(lambda *_: self._set_yt("privacy", self.cb_privacy.currentData()))
        self.inp_yt_desc = QPlainTextEdit(yt_cfg.get("description", ""))
        self.inp_yt_desc.setPlaceholderText("Descripción de los videos (opcional)")
        self.inp_yt_desc.setFixedHeight(64)
        self.inp_yt_desc.textChanged.connect(lambda: self._set_yt("description", self.inp_yt_desc.toPlainText()))
        self.chk_shorts = QCheckBox("Sumar #Shorts a la descripción")
        self.chk_shorts.setChecked(bool(yt_cfg.get("shorts_tag", True)))
        self.chk_shorts.toggled.connect(lambda v: self._set_yt("shorts_tag", bool(v)))
        form = ui.FormGrid()
        form.add_row("Se publican", self.cb_privacy, hint="Privado: los revisás en YouTube Studio antes de "
                                                          "hacerlos públicos.")
        form.add_row("Descripción", self.inp_yt_desc, align_top=True)
        form.add_row("", self.chk_shorts)
        yt.add(form)
        yt.add(ui.note("Hace falta un proyecto propio de Google Cloud (gratis, una vez): los pasos están en "
                       "la Ayuda. YouTube toma como Short un video vertical de hasta 3 minutos."))
        self._sync_youtube()
        return yt

    def _sync_youtube(self):
        if not hasattr(self, "lbl_yt"):
            return
        yt = self.youtube
        if yt.connected:
            self.lbl_yt.setText(f"Conectado a {yt.channel or 'tu canal'}.")
        elif yt.has_client:
            self.lbl_yt.setText("Credenciales cargadas. Falta conectar tu cuenta.")
        else:
            self.lbl_yt.setText("Sin conectar. Primero elegí el archivo de credenciales de Google Cloud.")
        waiting = getattr(self, "_yt_wait", None) is not None
        self.btn_yt_connect.setText("Cancelar" if waiting else ("Volver a conectar" if yt.connected else "Conectar"))
        self.btn_yt_connect.setEnabled(yt.has_client)
        self.btn_yt_disconnect.setVisible(yt.connected and not waiting)
        self.btn_yt_file.setEnabled(not waiting)
        for w in (getattr(self, "btn_upload", None), getattr(self, "chk_batch_upload", None)):
            if w is not None:
                w.setVisible(yt.connected)

    def _pick_yt_client(self):
        path, _ = QFileDialog.getOpenFileName(self.hub, "Credenciales de Google Cloud", os.path.expanduser("~"),
                                              "Credenciales (*.json)")
        if not path:
            return
        try:
            self.youtube.set_client(path)
        except YouTubeError as e:
            ui.set_status_text(self.lbl_yt_status, "error", str(e))
            return
        ui.set_status_text(self.lbl_yt_status, "ok", "Credenciales cargadas. Ahora tocá Conectar.")
        self._sync_youtube()

    def _connect_youtube(self):
        import threading
        if getattr(self, "_yt_wait", None) is not None:
            self._yt_wait.set()
            return
        self._yt_wait = threading.Event()
        cancel = self._yt_wait
        ui.set_status_text(self.lbl_yt_status, "idle", "Se abrió el navegador: elegí tu cuenta y dale permiso…")
        self._sync_youtube()

        def done(result):
            self._yt_wait = None
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_yt_status, "error", str(result))
            else:
                ui.set_status_text(self.lbl_yt_status, "ok", f"Listo: conectado a {result or 'tu canal'}.")
            self._sync_youtube()
        self.bridge.run(lambda: self.youtube.authorize(cancel=cancel), done)

    def _disconnect_youtube(self):
        self.bridge.run(self.youtube.disconnect, lambda _r: (
            ui.set_status_text(self.lbl_yt_status, "idle", "Cuenta desconectada."), self._sync_youtube()))

    def _set_yt(self, key, value):
        self.cfg.setdefault("youtube", {})[key] = value
        self._save()

    def _set(self, key, value):
        self.cfg[key] = value
        self.engine.apply_settings()
        self._save()

    def _set_own(self, key, value):
        self.cfg.setdefault("own", {})[key] = value
        self._save()

    def _spin(self, key, lo, hi, suffix):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int(self.cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: self._set(key, int(v)))
        return sp

    def _spin_own(self, key, lo, hi, suffix):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int((self.cfg.get("own") or {}).get(key, lo)))
        sp.valueChanged.connect(lambda v: self._set_own(key, int(v)))
        return sp

    def _pick_folder(self):
        path = QFileDialog.getExistingDirectory(self.hub, "Carpeta de los clips", self.library.folder)
        if not path:
            return
        if self.current:
            self._close_editor_clip()
        self.cfg["folder"] = path
        self._save()
        self.library.set_folder(path)
        self.lbl_folder.setText(self.library.folder)
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()

    def _start_replay(self):
        obs = self.hub.obs_controller
        ok, msg = obs.start_replay_buffer()
        if not ok and ("not configured" in msg.lower() or "not available" in msg.lower()):
            msg = "OBS no tiene el búfer de repetición activado en Ajustes → Salida."
        ui.set_status_text(self.lbl_obs, "ok" if ok else "error", msg)

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué hace")
        doc.paragraph("El Clipper mira directos de Kick (de cualquier canal, o el tuyo con OBS), encuentra los "
                      "mejores momentos y los corta en clips. Después los editás acá mismo: recortar, pasar a "
                      "vertical para TikTok, Shorts o Reels, título y subtítulos automáticos.")
        doc.heading("Canales de Kick")
        doc.steps([
            "En **En vivo**, escribí el nombre del canal (o pegá su link) y tocá **Vigilar canal**.",
            "La app guarda los últimos minutos del stream y lee su chat. Cuando el chat explota (muchos más "
            "mensajes que lo normal, risas, «clip»…) corta un clip solo.",
            "También escucha el stream: cuando suena entre lo más fuerte de todo lo que lleva (un grito, una "
            "carcajada) corta otro. Necesita unos 5 minutos escuchando para saber qué es lo normal.",
            "También podés tocar **Clip ahora** cuando veas algo bueno: el clip incluye lo que pasó antes.",
            "Los clips aparecen en **Clips**, con el chat de ese momento.",
        ])
        doc.heading("Tu stream")
        doc.steps([
            "En OBS: Ajustes → Salida → Búfer de repetición, activalo (2 minutos o más) y encendelo.",
            "Conectá OBS en **Control Deck → Conexión OBS**.",
            "En **Preferencias** del Clipper, prendé **Clipear mi stream**.",
            "Cortan clips: los picos de tu chat, `!clip` (de los mods, o de quien elijas), los regalos y "
            "donaciones grandes, las raids y la acción **Clipper: clip ahora** del Control Deck.",
        ])
        doc.heading("VODs")
        doc.steps([
            "En **VODs**, escribí el canal (o pegá el link de un VOD) y tocá **Ver VODs**.",
            "Elegí un VOD, cuántos momentos querés y tocá **Buscar momentos**.",
            "La app mide el chat de todo el stream y escucha el audio para encontrar gritos y "
            "carcajadas. Un pico de chat y un grito que caen juntos son un mismo momento, y vale más.",
            "Con **Todos los momentos fuertes** corta cada uno que valga la pena, sin un número fijo "
            "(en 12 horas de Spreen, unos 80). Un VOD de 12 horas tarda unos 15 minutos en total.",
            "Los clips aparecen en **Clips**, con el chat de ese momento y la hora del VOD.",
        ])
        doc.heading("Editor")
        doc.bullets([
            "Arrastrá las manijas de la línea de tiempo para dejar solo lo bueno.",
            "**Vertical: cámara arriba y juego abajo** necesita que marques la cámara sobre el cuadro "
            "(queda guardada para los próximos clips del mismo canal).",
            "**Transcribir** escucha el clip en tu compu (faster-whisper) y arma los subtítulos; "
            "podés corregir el texto antes de exportar.",
            "Lo exportado queda en la carpeta `exportados`, listo para subir.",
        ])
        doc.heading("Exportar varios")
        doc.bullets([
            "En **Clips**, elegí varios con Ctrl o Shift + clic y tocá **Exportar**.",
            "Cada uno sale con lo que tenga editado. Si nunca lo abriste: el formato por defecto, la cámara "
            "marcada de su canal y subtítulos automáticos (los transcribe solo).",
        ])
        doc.heading("Subir a YouTube")
        doc.steps([
            "Entrá a **console.cloud.google.com** y creá un proyecto (es gratis).",
            "En **APIs y servicios → Biblioteca**, habilitá **YouTube Data API v3**.",
            "En **Pantalla de consentimiento de OAuth**: tipo **Externo**, y sumá tu cuenta de Google como "
            "usuario de prueba.",
            "En **Credenciales → Crear credenciales → ID de cliente de OAuth**, elegí **App de escritorio** y "
            "descargá el archivo JSON.",
            "En **Preferencias** del Clipper: **Elegir credenciales** (ese archivo) y **Conectar**.",
        ])
        doc.bullets([
            "Mientras el proyecto está en prueba, Google vence el permiso a los 7 días. Para que no venza, "
            "en la pantalla de consentimiento tocá **Publicar app** (aparece un aviso de app sin verificar: "
            "es la tuya).",
            "YouTube deja subir hasta 100 videos por día. Un video vertical de hasta 3 minutos sale como Short.",
            "La cuenta conectada se guarda en tu usuario de Windows, no en los ajustes ni en las copias.",
        ])
        doc.note("Los clips de otros canales son contenido de ese streamer: para publicarlos o monetizarlos, "
                 "pedile permiso (muchos tienen programas de clippers). La música del stream puede traer "
                 "reclamos de derechos de autor.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def shutdown(self):
        if getattr(self, "player", None) is not None:
            self.player.stop()
        self.queue.cancel()
        if self.vod_job is not None:
            self.vod_job.cancel()
        shutil.rmtree(self.tmp, ignore_errors=True)
