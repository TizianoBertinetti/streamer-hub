"""Resumen (Después del directo): lo que pasó en el stream desde que se abrió la app.

Los números los lleva stream_summary.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
import os
import time

from PySide6.QtCore import QObject, QTimer, Slot
from PySide6.QtWidgets import QApplication, QFileDialog, QListWidget

from clip_widgets import VodGraph
from hub_server import sio_signals
from stream_summary import PLATFORM_NAMES, SessionStats, span_text
import ui_kit as ui


class SummaryUI(QObject):
    """`hub` es la ventana principal. QObject: el chat y los eventos llegan por señales de otro hilo."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.stats = SessionStats()
        sio_signals.chat_received.connect(self._on_chat)
        sio_signals.alert_received.connect(self._on_event)
        self.timer = QTimer(self)
        self.timer.setInterval(5000)
        self.timer.timeout.connect(self.refresh)

    @Slot(dict)
    def _on_chat(self, msg):
        self.stats.add_chat(msg)

    @Slot(dict)
    def _on_event(self, event):
        self.stats.add_event(event)

    def _clips(self):
        library = getattr(self.hub, "clip_library", None)
        if library is None:
            return 0
        return sum(1 for c in library.clips if (c.get("created") or c.get("t") or 0) >= self.stats.started)

    def create_page(self):
        body, lay = ui.page_body()

        totals = ui.Panel("Este stream", actions=[
            ui.button("Empezar de cero", "ghost", "small", on_click=self._reset,
                      tooltip="Borra la cuenta y arranca un resumen nuevo desde ahora"),
        ])
        self.lbl_totals = ui.label("", wrap=True)
        self.lbl_totals.setMinimumWidth(10)
        totals.add(self.lbl_totals)
        totals.add(ui.label("Mensajes por minuto", "fieldLabel"))
        self.graph = VodGraph()
        totals.add(self.graph)
        totals.add(ui.button_row(
            ui.button("Copiar resumen", "primary", on_click=self._copy),
            ui.button("Guardar…", on_click=self._save),
        ))
        self.lbl_done = ui.status_text()
        totals.add(self.lbl_done)
        totals.add(ui.note("Cuenta desde que abriste la app (o desde «Empezar de cero»). Al cerrarla se pierde: "
                           "guardalo antes si lo querés conservar."))

        events = ui.Panel("Eventos")
        self.lbl_events = ui.label("", wrap=True)
        self.lbl_events.setMinimumWidth(10)
        events.add(self.lbl_events)
        self.list_high = QListWidget()
        self.list_high.setMinimumHeight(120)
        events.add(self.list_high)

        top = ui.Panel("Los que más escribieron", grow=True)
        self.list_top = QListWidget()
        self.list_top.setMinimumHeight(260)
        top.add(self.list_top, 1)

        lay.addLayout(ui.columns([totals, events], [top], stretches=[3, 2]))
        self.refresh()
        self.timer.start()
        return body

    def refresh(self):
        if not hasattr(self, "lbl_totals"):
            return
        s = self.stats.summary(clips=self._clips())
        started = time.strftime("%H:%M", time.localtime(s["started"]))
        lines = [f"Desde las {started} · {span_text(s['duration'])}",
                 f"{s['messages']} mensajes de {s['chatters']} personas"]
        if s["platforms"]:
            lines.append(" · ".join(f"{name} {n}" for name, n in s["platforms"]))
        if s["peak"]:
            lines.append(f"Pico: {s['peak'][1]} mensajes en el minuto {s['peak'][0] + 1}")
        lines.append(f"Clips cortados: {s['clips']}")
        self.lbl_totals.setText("\n".join(lines))
        self.graph.set_values(self.stats.series(), s["duration"])
        self.lbl_events.setText("\n".join(
            f"{name}: {n}" + (f" (total {amount:g})" if amount else "") for name, n, amount in s["events"])
            or "Todavía no hubo follows, subs, regalos ni raids.")
        self.list_high.clear()
        for at, text in reversed(s["highlights"]):
            self.list_high.addItem(f"{time.strftime('%H:%M', time.localtime(at))}  {text}")
        self.list_top.clear()
        for i, (name, platform, n) in enumerate(s["top"], 1):
            self.list_top.addItem(f"{i}. {name} ({PLATFORM_NAMES.get(platform, platform)}) — {n}")

    def _reset(self):
        self.stats.reset()
        ui.set_status_text(self.lbl_done, "idle", "Resumen nuevo desde ahora.")
        self.refresh()

    def _copy(self):
        QApplication.clipboard().setText(self.stats.as_text(clips=self._clips()))
        ui.set_status_text(self.lbl_done, "ok", "○ Copiado.")

    def _save(self):
        name = f"resumen-stream-{time.strftime('%Y%m%d-%H%M')}.txt"
        path, _ = QFileDialog.getSaveFileName(self.hub, "Guardar resumen", os.path.join(os.path.expanduser("~"), name),
                                              "Texto (*.txt)")
        if not path:
            return
        try:
            with open(path, "w", encoding="utf-8") as f:
                f.write(self.stats.as_text(clips=self._clips()))
        except OSError as e:
            ui.set_status_text(self.lbl_done, "error", f"× No se pudo guardar: {e}")
            return
        ui.set_status_text(self.lbl_done, "ok", f"○ Guardado: {os.path.basename(path)}")
