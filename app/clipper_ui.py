"""Herramienta Clipper: vigilar canales, VODs, la biblioteca de clips y el editor.

La lógica vive en clipper.py (momentos), clipper_sources.py (video y chat), clip_vod.py (VODs),
clip_library.py, clip_render.py (ffmpeg), clip_subs.py (subtítulos), clip_export.py (exportar en
cola) y youtube_upload.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
from __future__ import annotations

import tempfile

from PySide6.QtCore import QObject, QTimer

import clip_export
from youtube_upload import YouTube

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
from clipper_live_ui import ClipperLiveMixin
from clipper_vods_ui import ClipperVodsMixin
from clipper_library_ui import ClipperLibraryMixin
from clipper_editor_ui import ClipperEditorMixin
from clipper_prefs_ui import ClipperPrefsMixin


class ClipperUI(ClipperLiveMixin, ClipperVodsMixin, ClipperLibraryMixin, ClipperEditorMixin, ClipperPrefsMixin, QObject):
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
