"""Primer arranque: un asistente de cuatro pasos (U-24 de la auditoría v2).

1. Tu canal de Kick (lo prueba y conecta el chat).
2. OBS: activar su WebSocket y conectarlo (para el Control Deck, las reglas y el Clipper).
3. Los overlays principales en OBS (chat y alertas).
4. Una alerta de prueba, para ver que todo llega a OBS.

Se abre sola la primera vez (mientras no haya ningún usuario cargado) y nunca más: todo se hace
después desde Chat → Panel, Control Deck → OBS y Ajustes. Cualquier paso se puede saltear.
"""
from PySide6.QtWidgets import QDialog, QLineEdit, QSpinBox, QStackedWidget, QVBoxLayout, QWidget

from hub_server import KickFetchThread
import ui_kit as ui

STEPS = 4


class WelcomeDialog(QDialog):
    """`hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.verified = ""          # usuario que Kick confirmó que existe
        self.setWindowTitle("Primeros pasos")
        self.setModal(True)
        self.setMinimumWidth(600)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(22, 20, 22, 18)
        lay.setSpacing(ui.GAP)

        self.lbl_step = ui.label("", "muted")
        lay.addWidget(self.lbl_step)
        self.pages = QStackedWidget()
        for page in (self._page_channel(), self._page_obs(), self._page_overlays(), self._page_test()):
            holder = QWidget()   # arriba: si no, toman el alto del paso más largo y quedan estirados
            box = QVBoxLayout(holder)
            box.setContentsMargins(0, 0, 0, 0)
            box.addWidget(page)
            box.addStretch(1)
            self.pages.addWidget(holder)
        lay.addWidget(self.pages)

        self.btn_back = ui.button("Atrás", "ghost", on_click=lambda: self._go(-1))
        self.btn_next = ui.button("Siguiente", "primary", on_click=lambda: self._go(1))
        self.btn_skip = ui.button("Ahora no", "ghost", on_click=self.reject)
        lay.addLayout(ui.button_row(self.btn_skip, self.btn_back, self.btn_next, align="right"))
        lay.addWidget(ui.note("Cada herramienta tiene un botón «Ayuda», arriba a la derecha, que explica cómo se usa."))
        hub.obs_worker.signals.connection_changed.connect(self._on_obs)
        self._show(0)

    # --- Pasos ---
    def _page_channel(self):
        panel = ui.Panel("Tu canal")
        panel.add(ui.label("Escribí tu usuario de Kick para conectar el chat. Las otras plataformas "
                           "(TikTok, Twitch, YouTube) se cargan después en Chat → Panel.", "muted", wrap=True))
        self.inp_user = QLineEdit()
        self.inp_user.setPlaceholderText("usuario de Kick")
        self.inp_user.returnPressed.connect(self.test_user)
        self.inp_user.textChanged.connect(self._on_typed)
        self.btn_test = ui.button("Probar", on_click=self.test_user)
        panel.add(ui.inline(self.inp_user, self.btn_test, spacing=6, stretch_end=False))
        self.lbl_test = ui.status_text()
        panel.add(self.lbl_test)
        return panel

    def _page_obs(self):
        panel = ui.Panel("OBS")
        panel.add(ui.label("Para que el Control Deck, las reglas y el Clipper manejen OBS: en OBS abrí "
                           "Herramientas → Ajustes del servidor WebSocket, tildá «Habilitar servidor "
                           "WebSocket» y copiá la contraseña (botón «Mostrar información de conexión»).",
                           "muted", wrap=True))
        form = ui.FormGrid()
        self.sp_obs_port = QSpinBox()
        self.sp_obs_port.setRange(1, 65535)
        self.sp_obs_port.setValue(int(self.hub.settings.get("obs_port", 4455)))
        form.add_row("Puerto", self.sp_obs_port)
        self.inp_obs_pwd = QLineEdit(self.hub.settings.get("obs_password", ""))
        self.inp_obs_pwd.setEchoMode(QLineEdit.Password)
        self.inp_obs_pwd.setPlaceholderText("la contraseña que muestra OBS")
        form.add_row("Contraseña", self.inp_obs_pwd)
        panel.add(form)
        self.lbl_obs = ui.status_text()
        panel.add(ui.inline(ui.button("Probar conexión", on_click=self._connect_obs), self.lbl_obs, spacing=8))
        panel.add(ui.note("Sin OBS abierto se puede seguir: se conecta solo cuando lo abras."))
        return panel

    def _page_overlays(self):
        panel = ui.Panel("Los overlays en OBS")
        panel.add(ui.label("En OBS, agregá cada link como Fuente → Navegador (1920×1080). El chat y las "
                           "alertas son los más usados; los demás están en Ajustes → Puertos y fuentes para OBS.",
                           "muted", wrap=True))
        form = ui.FormGrid()
        form.add_row("Chat", self.hub.obs_link("multichat"))
        form.add_row("Alertas", self.hub.obs_link("alerts"))
        panel.add(form)
        return panel

    def _page_test(self):
        panel = ui.Panel("Probar")
        panel.add(ui.label("Mandá una alerta de prueba: si los overlays están en OBS, se tiene que ver en la "
                           "escena.", "muted", wrap=True))
        self.lbl_alert = ui.status_text()
        panel.add(ui.inline(ui.button("Mandar alerta de prueba", on_click=self._test_alert), self.lbl_alert,
                            spacing=8))
        return panel

    # --- Navegación ---
    def _show(self, index):
        self.pages.setCurrentIndex(index)
        self.lbl_step.setText(f"Paso {index + 1} de {STEPS}")
        self.btn_back.setVisible(index > 0)
        self.btn_next.setText("Empezar" if index == STEPS - 1 else "Siguiente")

    def _go(self, delta):
        index = self.pages.currentIndex()
        if delta > 0 and index == 0:
            self._save_user()
        if delta > 0 and index == STEPS - 1:
            self.finish()
            return
        self._show(max(0, min(STEPS - 1, index + delta)))

    # --- Paso 1: canal ---
    def _on_typed(self, _text):
        self.verified = ""
        ui.set_status_text(self.lbl_test, "idle", "")

    def test_user(self):
        user = self.inp_user.text().strip().lstrip("@")
        if not user:
            ui.set_status_text(self.lbl_test, "warn", "Escribí tu usuario.")
            return
        self.btn_test.setEnabled(False)
        ui.set_status_text(self.lbl_test, "idle", f"Buscando a «{user}» en Kick…")
        self._thread = KickFetchThread(user)
        self._thread.finished.connect(lambda data: self._tested(user, data, None))
        self._thread.error.connect(lambda err: self._tested(user, None, err))
        self._thread.start()

    def _tested(self, user, data, err):
        self.btn_test.setEnabled(True)
        if user != self.inp_user.text().strip().lstrip("@"):
            return                  # cambió el texto mientras se buscaba
        if data is not None:
            self.verified = user
            self.hub.settings_ui.on_profile_fetched(data)
            ui.set_status_text(self.lbl_test, "ok", f"○ Canal encontrado: {data.get('username', user)}.")
        elif "404" in str(err):
            ui.set_status_text(self.lbl_test, "error", f"× No existe el canal «{user}» en Kick.")
        else:
            ui.set_status_text(self.lbl_test, "warn", "△ No se pudo consultar Kick ahora. Podés seguir igual: "
                                                      "el chat reintenta solo.")

    def _save_user(self):
        user = self.inp_user.text().strip().lstrip("@")
        if not user:
            return
        mc = self.hub.multichat_ui
        if mc.mc_inputs["kick"].text().strip() != user:
            mc.mc_inputs["kick"].setText(user)
            mc.save_and_connect_multichat()
        if hasattr(self.hub.settings_ui, "input_userid"):
            self.hub.settings_ui.input_userid.setText(user)
        if self.verified != user:
            self.hub.settings["kick_profile"] = user
            self.hub.schedule_settings_save()

    # --- Paso 2: OBS ---
    def _connect_obs(self):
        self.hub.settings["obs_port"] = self.sp_obs_port.value()
        self.hub.settings["obs_password"] = self.inp_obs_pwd.text()
        self.hub.schedule_settings_save()
        ui.set_status_text(self.lbl_obs, "idle", "Conectando…")
        self.hub.obs_worker.connect_now()

    def _on_obs(self, ok, _msg):
        if hasattr(self, "lbl_obs") and self.isVisible():
            ui.set_status_text(self.lbl_obs, "ok" if ok else "warn",
                               "○ Conectado a OBS." if ok else "△ No se pudo: ¿OBS está abierto y la contraseña "
                                                               "es la que muestra OBS?")

    # --- Paso 4: prueba ---
    def _test_alert(self):
        if not self.hub.socket_connected():
            ui.set_status_text(self.lbl_alert, "warn", "△ El servidor local todavía no arrancó: probá en unos segundos.")
            return
        user = self.inp_user.text().strip().lstrip("@") or "UsuarioDePrueba"
        self.hub.emit_socket("test_stream_event", {"type": "sub", "platform": "kick", "username": user})
        ui.set_status_text(self.lbl_alert, "ok", "○ Alerta enviada: mirá OBS.")

    def finish(self):
        self._save_user()
        self.accept()
