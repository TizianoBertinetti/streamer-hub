"""Pestañas del MultiChat: cuentas de cada plataforma, consola del servidor y chat en vivo.

Antes vivía en streamer_hub.pyw.
"""
import os

from PySide6.QtCore import Qt, QObject, QUrl
from PySide6.QtWidgets import QCheckBox, QMainWindow, QSpinBox, QWidget, QVBoxLayout, QHBoxLayout, QLineEdit

import hub_log
from hub_server import platform_icon, read_config, PLATFORMS, write_config, sio, obs_url
import ui_kit as ui


DEFAULT_BOTS = "nightbot, botrix, streamelements, fossabot, kickbot"


class MultiChatUI(QObject):
    """Pestañas del MultiChat: cuentas de cada plataforma, consola del servidor y chat en vivo. `hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.mc_inputs = {}

    def load_multichat_config(self):
        data = read_config()
        self.mc_inputs['kick'].setText(data.get("kickUsername", ""))
        self.mc_inputs['tiktok'].setText(data.get("tiktokUsername", ""))
        self.mc_inputs['twitch'].setText(data.get("twitchUsername", ""))
        self.mc_inputs['youtube'].setText(data.get("youtubeId", ""))
        self.mc_mention.setText(data.get("mentionKeyword", ""))
        filters = data.get("chatFilters") or {}
        self.chk_hide_cmds.setChecked(bool(filters.get("hideCommands", False)))
        self.inp_hide_users.setText(filters.get("hiddenUsers", DEFAULT_BOTS if "chatFilters" not in data else ""))
        self.inp_hide_words.setText(filters.get("hiddenWords", ""))
        self.sp_history.setValue(int(data.get("chatHistoryMinutes", 30)))

    def save_filters(self):
        data = read_config()
        data["chatFilters"] = {"hideCommands": self.chk_hide_cmds.isChecked(),
                               "hiddenUsers": self.inp_hide_users.text().strip(),
                               "hiddenWords": self.inp_hide_words.text().strip()}
        data["chatHistoryMinutes"] = self.sp_history.value()
        write_config(data)
        if self.hub.server.state == "running":
            self.hub.server.push_filters({"chatFilters": data["chatFilters"],
                                          "chatHistoryMinutes": data["chatHistoryMinutes"]})
        ui.set_status_text(self.lbl_filters, "ok", "○ Filtros guardados: ya se aplican en el chat.")

    def use_kick_username(self, username):
        """El usuario de Kick que se eligió en Ajustes → Perfil: el Chat usa el mismo (U-09)."""
        if self.mc_inputs['kick'].text().strip().lower() != username.lower():
            self.mc_inputs['kick'].setText(username)
            self.save_and_connect_multichat()

    def save_and_connect_multichat(self):
        data = read_config()
        old_kick = data.get("kickUsername", "")
        data["kickUsername"] = self.mc_inputs['kick'].text().strip()
        if data["kickUsername"] and data["kickUsername"].lower() != old_kick.lower():
            self.hub.settings_ui.use_kick_username(data["kickUsername"])
        data["tiktokUsername"] = self.mc_inputs['tiktok'].text().strip()
        data["twitchUsername"] = self.mc_inputs['twitch'].text().strip()
        data["youtubeId"] = self.mc_inputs['youtube'].text().strip()
        data["mentionKeyword"] = self.mc_mention.text().strip()

        write_config(data)

        # Con el servidor andando no hace falta reiniciarlo: /api/config reconecta las plataformas
        if self.hub.server.state == "running":
            self.hub.server.push_config(data)
        else:
            self.hub.server.restart()

    def append_server_log(self, line):
        if hasattr(self, 'server_console'):
            self.server_console.appendPlainText(line)

    def update_multichat_status(self, platform_status):
        # platform_status -> {"kick": true, "tiktok": false, ...}
        if platform_status.get("kickChatroomId"):
            self.kick_chatroom_id = platform_status["kickChatroomId"]
        errors = platform_status.get("errors") or {}
        problems = []
        for plat, name, _icon in PLATFORMS:
            if plat not in platform_status:
                continue
            if platform_status[plat]:
                self.hub.set_status(plat, "ok", "Conectado")
            elif errors.get(plat):
                # El motivo va aparte (es largo): acá solo que hay un problema
                self.hub.set_status(plat, "warn", "Sin conexión")
                problems.append(f"{name}: {errors[plat]}")
            else:
                self.hub.set_status(plat, "idle", "Desconectado")
        self.hub.show_platform_problems(problems)

    def open_log(self):
        if os.path.exists(hub_log.LOG_PATH):
            os.startfile(hub_log.LOG_PATH)  # noqa: S606 - abre el registro con el programa de Windows

    def create_multichat_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué hace")
        doc.paragraph("Junta en un solo chat los mensajes de **Kick**, **TikTok**, **Twitch** y **YouTube**, "
                      "con badges y emotes de Kick y 7TV. El servidor local lo publica como fuente de "
                      "navegador para OBS.")
        doc.heading("Cómo se usa")
        doc.steps([
            "En **Panel**, cargá tu usuario de cada plataforma. En YouTube va el `@canal` o el ID del canal.",
            "Tocá **Guardar y conectar**: el servidor reconecta las plataformas sin reiniciarse.",
            "Copiá el **Link para OBS** y agregalo en OBS como *Fuente de navegador*.",
            "En **Chat en vivo** ves el mismo overlay dentro de la app, o en una ventana flotante "
            "siempre visible.",
            "En **Escribir y moderar** conectás tu cuenta de Kick para mandar mensajes al chat y "
            "suspender o banear usuarios sin salir de la app.",
        ])
        doc.note("El servidor local arranca solo con la app. Si todavía no estás en vivo en TikTok o YouTube, "
                 "reintenta solo; si una plataforma no conecta, el motivo aparece debajo de su estado. "
                 "Todo queda guardado en un archivo: **Abrir registro**, en la consola del Panel.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_multichat_dash(self):
        body, lay = ui.page_body()

        accounts = ui.Panel("Cuentas")
        form = ui.FormGrid()
        placeholders = {
            "kick": "usuario de Kick",
            "tiktok": "usuario de TikTok (sin @)",
            "twitch": "usuario de Twitch",
            "youtube": "@canal o ID del canal",
        }
        for key, name, icon in PLATFORMS:
            inp = QLineEdit()
            inp.setPlaceholderText(placeholders[key])
            self.mc_inputs[key] = inp
            form.add_row(ui.icon_label(name, platform_icon(icon)), inp)
        form.add_spacing(4)
        self.mc_mention = QLineEdit()
        self.mc_mention.setPlaceholderText("vacío = tus nombres de cuenta · separadas por coma")
        form.add_row("Resaltar menciones de", self.mc_mention)
        accounts.add(form)
        accounts.add(ui.note("Los mensajes que nombran estas palabras se resaltan en el chat de la app "
                             "(no en OBS)."))
        accounts.add(ui.button_row(
            ui.button("Guardar y conectar", "primary", on_click=self.save_and_connect_multichat), align="right"))

        filters = ui.Panel("Qué se ve en el chat")
        self.chk_hide_cmds = QCheckBox("Ocultar los comandos (mensajes que empiezan con !)")
        self.inp_hide_users = QLineEdit()
        self.inp_hide_users.setPlaceholderText("usuarios separados por coma (bots, por ejemplo)")
        self.inp_hide_words = QLineEdit()
        self.inp_hide_words.setPlaceholderText("palabras o frases separadas por coma")
        self.sp_history = QSpinBox()
        self.sp_history.setRange(0, 720)
        self.sp_history.setSuffix(" min")
        self.sp_history.setSpecialValueText("No mostrar")
        fform = ui.FormGrid()
        fform.add_row("", self.chk_hide_cmds)
        fform.add_row("No mostrar a", self.inp_hide_users)
        fform.add_row("No mostrar si dice", self.inp_hide_words)
        fform.add_row("Mensajes anteriores", self.sp_history,
                      hint="Al abrir el chat de la app (o reiniciar el servidor) se muestran los de los últimos "
                           "minutos. En OBS no: ahí los mensajes se van solos.")
        filters.add(fform)
        filters.add(ui.button_row(ui.button("Guardar filtros", on_click=self.save_filters), align="right"))
        self.lbl_filters = ui.status_text()
        filters.add(self.lbl_filters)
        filters.add(ui.note("Solo cambia lo que se dibuja en el chat (en la app y en OBS): los comandos, el "
                            "texto a voz, los puntos y los juegos siguen leyendo todos los mensajes."))

        status = ui.Panel("Estado en vivo")
        status.add(self.hub.status_rows([("server", "Servidor local", None)] + PLATFORMS))
        status.add(self.hub.platform_problems_label())

        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("multichat"))
        obs.add(ui.note("Agregalo en OBS como Fuente de navegador."))

        lay.addLayout(ui.columns([accounts, filters], [status, obs]))

        self.server_console = ui.console()
        self.server_console.setMinimumHeight(170)
        console = ui.Panel("Consola del servidor", grow=True, actions=[
            ui.button("Abrir registro", "ghost", "small", on_click=self.open_log,
                      tooltip="El archivo con todo lo que mostró esta consola, también de sesiones anteriores"),
            ui.button("Reiniciar servidor", "ghost", "small", on_click=self.hub.server.restart),
        ])
        console.add(self.server_console, 1)
        lay.addWidget(console, 1)
        return body

    def create_multichat_viewer(self):
        body, lay = ui.page_body(scroll=False)
        bar = QHBoxLayout()
        bar.addWidget(ui.label("El overlay del chat, tal como se ve en OBS.", "muted"))
        bar.addStretch(1)
        bar.addWidget(ui.button("Abrir ventana flotante", on_click=self.open_floating_chat,
                                tooltip="Ventana siempre visible con el chat"))
        lay.addLayout(bar)
        self.web_chat_view = self.hub.make_preview_view()
        lay.addWidget(self.hub.preview_frame(self.web_chat_view), 1)
        return body

    def open_floating_chat(self):
        if not hasattr(self, 'floating_chat_win') or not self.floating_chat_win.isVisible():
            self.floating_chat_win = QMainWindow(self.hub)
            self.floating_chat_win.setWindowTitle("Chat flotante · MultiChat")
            self.floating_chat_win.resize(350, 600)

            # Mantener siempre por encima (Always on Top)
            self.floating_chat_win.setWindowFlags(Qt.Window | Qt.WindowStaysOnTopHint)

            cw = QWidget()
            cl = QVBoxLayout(cw)
            cl.setContentsMargins(0,0,0,0)

            self.floating_web_view = self.hub.make_preview_view()
            if sio.connected:
                self.floating_web_view.setUrl(QUrl(obs_url("multichat")))
            cl.addWidget(self.floating_web_view)

            self.floating_chat_win.setCentralWidget(cw)
            self.floating_chat_win.show()
