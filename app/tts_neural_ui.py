"""Panel «Voces neuronales» del TTS: instalar Piper y bajar o borrar voces.

Las voces y el motor están en tts_neural.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
import sys
import threading

from PySide6.QtCore import QObject, QProcess, Signal, Slot
from PySide6.QtWidgets import QComboBox, QProgressBar

import tts_neural as neural
from hub_paths import PIP_USER
import ui_kit as ui


class NeuralVoicesUI(QObject):
    """`hub` es la ventana principal. QObject: la bajada avisa desde otro hilo por señales."""

    progress = Signal(float)
    finished = Signal(str, str)         # nombre de la voz, error

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self._cancel = threading.Event()
        self._busy = False
        self.progress.connect(self._on_progress)
        self.finished.connect(self._on_finished)

    def create_panel(self):
        panel = ui.Panel("Voces neuronales")
        panel.add(ui.label("Suenan mucho más naturales que las de Windows y andan sin internet. Cada voz se baja "
                           "una sola vez.", "muted", wrap=True))
        self.cb_voice = QComboBox()
        self.btn_install = ui.button("Instalar voces neuronales", "primary", on_click=self._install)
        self.btn_get = ui.button("Bajar voz", "primary", on_click=self._download)
        self.btn_cancel = ui.button("Cancelar", on_click=self._cancel.set)
        self.btn_remove = ui.button("Borrar", "ghost", on_click=self._remove)
        panel.add(self.cb_voice)
        panel.add(ui.button_row(self.btn_install, self.btn_get, self.btn_cancel, self.btn_remove))
        self.bar = QProgressBar()
        self.bar.setRange(0, 1000)
        self.bar.setTextVisible(False)
        self.bar.setFixedHeight(6)
        self.bar.hide()
        panel.add(self.bar)
        self.lbl = ui.status_text()
        self.lbl.setWordWrap(True)
        panel.add(self.lbl)
        panel.add(ui.note("Las bajadas aparecen arriba, en «Voces disponibles», como una voz más: se les puede "
                          "dar un comando, dejarlas de voz por defecto o elegirlas con !voz."))
        self.cb_voice.currentIndexChanged.connect(lambda *_: self._sync())
        self._fill()
        return panel

    def _fill(self):
        have = set(neural.installed())
        current = self.cb_voice.currentData()
        self.cb_voice.blockSignals(True)
        self.cb_voice.clear()
        for key, name, _folder, size in neural.CATALOG:
            self.cb_voice.addItem(f"{name} — bajada" if key in have else f"{name} — {size} MB", key)
        self.cb_voice.setCurrentIndex(max(0, self.cb_voice.findData(current)))
        self.cb_voice.blockSignals(False)
        self._sync()

    def _sync(self):
        ok = neural.available()
        have = self.cb_voice.currentData() in neural.installed()
        self.btn_install.setVisible(not ok)
        self.cb_voice.setEnabled(ok and not self._busy)
        self.btn_get.setVisible(ok and not have and not self._busy)
        self.btn_remove.setVisible(ok and have and not self._busy)
        self.btn_cancel.setVisible(self._busy)
        self.bar.setVisible(self._busy)
        if not ok and not self.lbl.text():
            ui.set_status_text(self.lbl, "idle", "Falta instalar el motor de voces (una vez, unos 50 MB).")

    def _worker(self):
        return self.hub.tts_engine.workers.get("neural")

    # --- Instalar Piper ---
    def _install(self):
        self.btn_install.setEnabled(False)
        ui.set_status_text(self.lbl, "idle", "Instalando… (puede tardar un par de minutos)")
        proc = QProcess(self)
        self._pip = proc
        proc.setProgram(sys.executable.replace("pythonw.exe", "python.exe"))
        proc.setArguments(["-m", "pip", "install", *PIP_USER, "piper-tts"])

        def done(code, _status):
            self.btn_install.setEnabled(True)
            if code == 0:
                import importlib
                importlib.invalidate_caches()
                ui.set_status_text(self.lbl, "ok", "○ Listo. Elegí una voz y bajala.")
            else:
                err = bytes(proc.readAllStandardError()).decode("utf-8", "replace").strip().splitlines()
                ui.set_status_text(self.lbl, "error", "× No se pudo instalar: " + (err[-1] if err else str(code)))
            self._sync()
        proc.finished.connect(done)
        proc.start()

    # --- Bajar y borrar voces ---
    def _download(self):
        key = self.cb_voice.currentData()
        if not key or self._busy:
            return
        self._busy = True
        self._cancel.clear()
        self.bar.setValue(0)
        ui.set_status_text(self.lbl, "idle", f"Bajando {neural.BY_KEY[key][0]}…")
        self._sync()

        def job():
            try:
                name = neural.download(key, progress=self.progress.emit, cancel=self._cancel)
                self.finished.emit(name, "")
            except Exception as e:  # noqa: BLE001 - se muestra en la app
                self.finished.emit("", str(e) or type(e).__name__)
        threading.Thread(target=job, daemon=True, name="tts-voz").start()

    @Slot(float)
    def _on_progress(self, frac):
        self.bar.setValue(int(frac * 1000))

    @Slot(str, str)
    def _on_finished(self, name, error):
        self._busy = False
        if error:
            cancelled = error == "Cancelado."
            ui.set_status_text(self.lbl, "idle" if cancelled else "error",
                               error if cancelled else f"× No se pudo bajar: {error}")
        else:
            ui.set_status_text(self.lbl, "ok", f"○ {name} lista: ya está en «Voces disponibles».")
            worker = self._worker()
            if worker is not None:
                worker.refresh()
        self._fill()

    def _remove(self):
        key = self.cb_voice.currentData()
        if not key:
            return
        name = neural.voice_name(key)
        neural.remove(key)
        self.hub.tts_engine.forget_voice(name)
        ui.set_status_text(self.lbl, "idle", f"{neural.BY_KEY[key][0]} borrada.")
        self._fill()
