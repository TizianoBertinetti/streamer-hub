"""Primer arranque: pide el usuario de Kick, lo prueba y muestra el link del chat para OBS.

Se abre sola la primera vez (mientras no haya ningún usuario cargado) y nunca más: lo mismo se
hace después desde MultiChat → Panel y Ajustes.
"""
from PySide6.QtWidgets import QDialog, QLineEdit, QVBoxLayout

from hub_server import KickFetchThread
import ui_kit as ui


class WelcomeDialog(QDialog):
    """`hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.verified = ""          # usuario que Kick confirmó que existe
        self.setWindowTitle("Primeros pasos")
        self.setModal(True)
        self.setMinimumWidth(560)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(22, 20, 22, 18)
        lay.setSpacing(ui.GAP)

        intro = ui.Panel("1 · Tu canal")
        intro.add(ui.label("Escribí tu usuario de Kick para conectar el chat. Las otras plataformas "
                           "(TikTok, Twitch, YouTube) se cargan después en MultiChat → Panel.", "muted", wrap=True))
        self.inp_user = QLineEdit()
        self.inp_user.setPlaceholderText("usuario de Kick")
        self.inp_user.returnPressed.connect(self.test_user)
        self.inp_user.textChanged.connect(self._on_typed)
        self.btn_test = ui.button("Probar", on_click=self.test_user)
        intro.add(ui.inline(self.inp_user, self.btn_test, spacing=6, stretch_end=False))
        self.lbl_test = ui.status_text()
        intro.add(self.lbl_test)
        lay.addWidget(intro)

        obs = ui.Panel("2 · El chat en OBS")
        obs.add(ui.label("Copiá este link y agregalo en OBS como Fuente de navegador. Los links de las demás "
                         "herramientas están en Ajustes → Puertos y fuentes para OBS.", "muted", wrap=True))
        obs.add(hub.obs_link("multichat"))
        lay.addWidget(obs)

        self.btn_start = ui.button("Guardar y empezar", "primary", on_click=self.finish)
        lay.addLayout(ui.button_row(ui.button("Ahora no", "ghost", on_click=self.reject), self.btn_start,
                                    align="right"))
        lay.addWidget(ui.note("Cada herramienta tiene un botón «Ayuda», arriba a la derecha, que explica cómo se usa."))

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
            ui.set_status_text(self.lbl_test, "warn", f"△ No se pudo consultar Kick ({err}). Podés guardar "
                                                      "igual: el chat reintenta solo.")

    def finish(self):
        user = self.inp_user.text().strip().lstrip("@")
        if user:
            mc = self.hub.multichat_ui
            mc.mc_inputs["kick"].setText(user)
            mc.save_and_connect_multichat()
            if hasattr(self.hub.settings_ui, "input_userid"):
                self.hub.settings_ui.input_userid.setText(user)
            if self.verified != user:
                self.hub.settings["kick_profile"] = user
                self.hub.schedule_settings_save()
        self.accept()
