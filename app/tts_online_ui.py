"""Panel «Voces en línea» del TTS: sumar las voces de Streamlabs y de Microsoft.

Las voces y los pedidos están en tts_online.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
import sys

from PySide6.QtCore import QObject, QProcess
from PySide6.QtWidgets import QCheckBox, QComboBox

import tts_online as online
from hub_paths import PIP_USER
import ui_kit as ui

SAMPLE = "Hola chat, así suena esta voz."


class OnlineVoicesUI(QObject):
    """`hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub

    def create_panel(self):
        panel = ui.Panel("Voces en línea")
        panel.add(ui.label("Las voces que usan Streamlabs y Microsoft, más naturales que las de Windows. "
                           "No piden cuenta.", "muted", wrap=True))
        # Arriba y no en la nota del final: es lo primero que hay que saber antes de usarlas (U-11)
        privacy = ui.status_text()
        ui.set_status_text(privacy, "warn", "Privacidad: el texto de cada mensaje que se lee (lo que escriben "
                                            "en el chat) se manda a Streamlabs o a Microsoft para armar el audio.")
        privacy.setWordWrap(True)
        panel.add(privacy)
        self.cb_voice = QComboBox()
        self.btn_install = ui.button("Instalar voces de Microsoft", "primary", on_click=self._install)
        self.btn_add = ui.button("Agregar", "primary", on_click=self._add)
        self.btn_remove = ui.button("Quitar", on_click=self._remove)
        self.btn_test = ui.button("Escuchar", "ghost", on_click=self._test)
        panel.add(self.cb_voice)
        panel.add(ui.button_row(self.btn_install, self.btn_add, self.btn_remove, self.btn_test))
        self.lbl = ui.status_text()
        self.lbl.setWordWrap(True)
        panel.add(self.lbl)
        panel.add(ui.note("Necesitan internet. Las agregadas aparecen arriba, en «Voces disponibles», como "
                          "una voz más."))
        self.cb_streamlabs = QCheckBox("Mostrar también las voces de Streamlabs (uso no oficial)")
        self.cb_streamlabs.setChecked(online.streamlabs_allowed(self.hub.settings["tts"]))
        self.cb_streamlabs.toggled.connect(self._set_streamlabs)
        panel.add(self.cb_streamlabs)
        panel.add(ui.note("Streamlabs no ofrece estas voces al público: la app las pide como si fuera su página. "
                          "Pueden dejar de andar sin aviso y van en contra de sus términos de uso."))
        self.cb_voice.currentIndexChanged.connect(lambda *_: self._sync())
        self._fill()
        return panel

    def _set_streamlabs(self, on):
        tts = self.hub.settings["tts"]
        tts["streamlabs_voices"] = bool(on)
        if not on:
            tts["online_voices"] = [k for k in self._chosen() if not str(k).startswith("sl-")]
        self.hub.schedule_settings_save()
        self._refresh_engine()
        self._fill()

    def _chosen(self):
        return self.hub.settings["tts"].setdefault("online_voices", [])

    def _fill(self):
        chosen = set(self._chosen())
        current = self.cb_voice.currentData()
        self.cb_voice.blockSignals(True)
        self.cb_voice.clear()
        for key, name, provider, _voice in online.catalog(self.hub.settings["tts"]):
            mark = " — agregada" if key in chosen else ""
            self.cb_voice.addItem(f"{name} · {online.PROVIDERS[provider]}{mark}", key)
        self.cb_voice.setCurrentIndex(max(0, self.cb_voice.findData(current)))
        self.cb_voice.blockSignals(False)
        self._sync()

    def _sync(self):
        key = self.cb_voice.currentData()
        missing = bool(key) and online.BY_KEY[key][1] == "edge" and not online.edge_available()
        added = key in self._chosen()
        self.btn_install.setVisible(missing)
        self.btn_add.setVisible(not missing and not added)
        self.btn_remove.setVisible(not missing and added)
        self.btn_test.setVisible(not missing)
        if missing:
            ui.set_status_text(self.lbl, "idle", "Las de Microsoft piden instalar un paquete chico (una vez).")
        elif self.lbl.text().startswith("Las de Microsoft piden"):
            ui.set_status_text(self.lbl, "idle", "")

    def _worker(self):
        return self.hub.tts_engine.workers.get("online")

    # --- Instalar edge-tts ---
    def _install(self):
        self.btn_install.setEnabled(False)
        ui.set_status_text(self.lbl, "idle", "Instalando… (menos de un minuto)")
        proc = QProcess(self)
        self._pip = proc
        proc.setProgram(sys.executable.replace("pythonw.exe", "python.exe"))
        proc.setArguments(["-m", "pip", "install", *PIP_USER, "--upgrade", "edge-tts"])

        def done(code, _status):
            self.btn_install.setEnabled(True)
            if code == 0:
                import importlib
                importlib.invalidate_caches()
                ui.set_status_text(self.lbl, "ok", "○ Listo. Elegí una voz y agregala.")
                self._refresh_engine()      # por si ya había voces de Microsoft elegidas
            else:
                err = bytes(proc.readAllStandardError()).decode("utf-8", "replace").strip().splitlines()
                ui.set_status_text(self.lbl, "error", "× No se pudo instalar: " + (err[-1] if err else str(code)))
            self._sync()
        proc.finished.connect(done)
        proc.start()

    # --- Agregar, quitar y probar ---
    def _refresh_engine(self):
        worker = self._worker()
        if worker is not None:
            worker.refresh()

    def _add(self):
        key = self.cb_voice.currentData()
        if not key or key in self._chosen():
            return
        self._chosen().append(key)
        self.hub.schedule_settings_save()
        self._refresh_engine()
        ui.set_status_text(self.lbl, "ok", f"○ {online.BY_KEY[key][0]} agregada: ya está en «Voces disponibles».")
        self._fill()

    def _remove(self):
        key = self.cb_voice.currentData()
        if not key or key not in self._chosen():
            return
        self._chosen().remove(key)
        self.hub.schedule_settings_save()
        self.hub.tts_engine.forget_voice(online.voice_name(key))
        ui.set_status_text(self.lbl, "idle", f"{online.BY_KEY[key][0]} quitada.")
        self._fill()

    def _test(self):
        key = self.cb_voice.currentData()
        if key:
            ui.set_status_text(self.lbl, "idle", "Pidiendo el audio… Si falla, el motivo queda en TTS → Registro.")
            self.hub.tts_engine.speak_test(online.voice_name(key), SAMPLE)
