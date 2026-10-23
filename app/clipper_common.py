"""Lo que comparten las pestañas del Clipper: estados, el puente entre hilos y la fila de un canal vigilado."""
from __future__ import annotations

import os
import sys
import threading

from PySide6.QtCore import QObject, QSize, Signal, Slot
from PySide6.QtWidgets import (
    QVBoxLayout,
    QWidget,
)

import ui_kit as ui
from clip_widgets import ActivityGraph, clock
from clipper import SENSITIVITY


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
