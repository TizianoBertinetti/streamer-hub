"""Alertas → Importar: donaciones de Streamlabs y StreamElements como alertas de la app.

Las conexiones están en alert_sources.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
import time

from PySide6.QtCore import QObject, Slot
from PySide6.QtWidgets import QLineEdit

from alert_sources import NAMES, SOURCES, ExternalAlerts, donation
import ui_kit as ui

WHERE = {
    "streamlabs": "En streamlabs.com: Ajustes → Ajustes de API → API Tokens → «Your Socket API Token».",
    "streamelements": "En streamelements.com: tu cuenta (arriba a la derecha) → Canales → Mostrar secretos → "
                      "«JWT Token».",
}


class AlertSourcesUI(QObject):
    """`hub` es la ventana principal. QObject: el estado y las donaciones llegan desde hilos de red."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.sources = ExternalAlerts(parent=self)
        self.sources.status.connect(self._on_status)
        self.sources.event.connect(self._on_event)
        self.inputs, self.badges, self.buttons = {}, {}, {}

    def create_page(self):
        body, lay = ui.page_body()
        panels = []
        for key, name in SOURCES:
            panel = ui.Panel(name)
            badge = ui.StatusBadge()
            badge.set_state(*self.sources.states[key])
            self.badges[key] = badge
            inp = QLineEdit(self.sources.tokens.get(key, ""))
            inp.setEchoMode(QLineEdit.Password)
            inp.setPlaceholderText("Pegá acá el token")
            inp.returnPressed.connect(lambda k=key: self._connect(k))
            self.inputs[key] = inp
            form = ui.FormGrid()
            form.add_row("Estado", badge)
            form.add_row("Token", inp)
            panel.add(form)
            off = ui.button("Desconectar", on_click=lambda _=False, k=key: self._disconnect(k))
            self.buttons[key] = off
            panel.add(ui.button_row(
                ui.button("Guardar y conectar", "primary", on_click=lambda _=False, k=key: self._connect(k)),
                off,
                ui.button("Probar", "ghost", on_click=lambda _=False, k=key: self._test(k),
                          tooltip="Muestra una donación de prueba como si llegara de esta fuente"),
            ))
            panel.add(ui.note(WHERE[key]))
            panels.append(panel)

        self.list_log = ui.log_list(220)
        log = ui.Panel("Donaciones recibidas", grow=True)
        log.add(self.list_log, 1)
        log.add(ui.note("Entran como alertas de tipo «Donación»: se ven en el overlay, las lee el texto a voz, "
                        "cuentan para las metas y el ranking, y respetan el mínimo de Alertas → Panel. Solo se "
                        "importan donaciones: los follows y subs ya los lee la app de cada plataforma. El token "
                        "es como una contraseña: queda guardado solo en esta compu, fuera de las copias."))

        lay.addLayout(ui.columns(panels, [log], stretches=[1, 1]))
        self._sync()
        return body

    def _sync(self):
        for key, btn in self.buttons.items():
            btn.setVisible(key in self.sources.tokens)

    def _connect(self, key):
        self.sources.set_token(key, self.inputs[key].text())
        self._sync()

    def _disconnect(self, key):
        self.inputs[key].clear()
        self.sources.set_token(key, "")
        self._sync()

    def _test(self, key):
        self._on_event(donation(key, "UsuarioDePrueba", 5, "USD", "¡Gracias por el stream!"))

    @Slot(str, str, str)
    def _on_status(self, source, state, text):
        if source in self.badges:
            self.badges[source].set_state(state, text)
            self.badges[source].setToolTip(text)

    @Slot(dict)
    def _on_event(self, ev):
        self.hub.emit_socket("external_stream_event", ev)
        if hasattr(self, "list_log"):
            note = f" — {ev['message']}" if ev.get("message") else ""
            ui.append_log(self.list_log, f"○ {time.strftime('%H:%M')}  {NAMES.get(ev['platform'], ev['platform'])}: "
                                         f"{ev['username']} donó {ev['amountText']}{note}", newest_first=True)
