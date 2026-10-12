"""MultiChat → Escribir y moderar: mandar mensajes al chat de Kick y suspender o banear usuarios.

La cuenta y los pedidos están en kick_api.py. Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
import threading

from PySide6.QtCore import QObject, Qt, Signal, Slot
from PySide6.QtWidgets import QLineEdit, QListWidget, QListWidgetItem, QMessageBox

from hub_server import sio_signals
from kick_api import MAX_MESSAGE, REDIRECT, KickAccount, KickError
import ui_kit as ui

KEEP = 300      # mensajes de Kick que se guardan en la lista


class ChatModUI(QObject):
    """`hub` es la ventana principal. QObject: los resultados llegan desde hilos por la señal `done`."""

    done = Signal(object, object)       # (qué hacer con el resultado, resultado o error)

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.account = KickAccount()
        self.broadcaster_id = None
        self.done.connect(self._on_done)
        sio_signals.status_updated.connect(self._on_status)
        sio_signals.chat_received.connect(self._on_chat)

    def _run(self, fn, callback):
        def job():
            try:
                result = fn()
            except KickError as e:
                result = e
            except Exception as e:  # noqa: BLE001 - se muestra en la app
                result = KickError(f"{type(e).__name__}: {e}")
            self.done.emit(callback, result)
        threading.Thread(target=job, daemon=True, name="kick-api").start()

    @Slot(object, object)
    def _on_done(self, callback, result):
        callback(result)

    # ------------------------------------------------------------------
    def create_page(self):
        body, lay = ui.page_body()

        acc = ui.Panel("Cuenta de Kick")
        self.inp_id = QLineEdit(self.account.data.get("client_id", ""))
        self.inp_id.setPlaceholderText("Client ID de tu app de Kick")
        self.inp_secret = QLineEdit(self.account.data.get("client_secret", ""))
        self.inp_secret.setPlaceholderText("Client Secret")
        self.inp_secret.setEchoMode(QLineEdit.Password)
        form = ui.FormGrid()
        form.add_row("Client ID", self.inp_id)
        form.add_row("Client Secret", self.inp_secret)
        acc.add(form)
        acc.add(ui.label("Redirect URL (para pegar en tu app de Kick)", "fieldLabel"))
        acc.add(ui.CopyField(REDIRECT))
        self.btn_connect = ui.button("Conectar", "primary", on_click=self._connect)
        self.btn_disconnect = ui.button("Desconectar", on_click=self._disconnect)
        acc.add(ui.button_row(self.btn_connect, self.btn_disconnect))
        self.lbl_account = ui.status_text()
        self.lbl_account.setWordWrap(True)
        acc.add(self.lbl_account)
        acc.add(ui.note("Una sola vez: en kick.com → Ajustes → Desarrollador creá una app, pegá en ella la "
                        "Redirect URL de arriba y dale permiso para leer tu usuario, escribir en el chat y moderar "
                        "bans. Después copiá acá su Client ID y su Client Secret. Quedan guardados solo en esta "
                        "compu, fuera de las copias de seguridad."))

        write = ui.Panel("Escribir en el chat")
        self.inp_msg = QLineEdit()
        self.inp_msg.setMaxLength(MAX_MESSAGE)
        self.inp_msg.setPlaceholderText("Mensaje para el chat de Kick")
        self.inp_msg.returnPressed.connect(self._send)
        self.btn_send = ui.button("Enviar", "primary", on_click=self._send)
        write.add(ui.inline(self.inp_msg, self.btn_send, spacing=6, stretch_end=False))
        self.lbl_send = ui.status_text()
        self.lbl_send.setWordWrap(True)
        write.add(self.lbl_send)

        mod = ui.Panel("Moderar", grow=True)
        mod.add(ui.label("Elegí un mensaje del chat de Kick para actuar sobre quien lo escribió.", "muted", wrap=True))
        self.list_chat = QListWidget()
        self.list_chat.setMinimumHeight(240)
        self.list_chat.setWordWrap(True)
        self.list_chat.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.list_chat.currentItemChanged.connect(lambda *_: self._sync())
        mod.add(self.list_chat, 1)
        self.btn_timeout = ui.button("Suspender 10 min", on_click=lambda: self._moderate(10))
        self.btn_ban = ui.button("Banear", "danger", on_click=lambda: self._moderate(None))
        self.btn_unban = ui.button("Quitar ban", "ghost", on_click=self._unban)
        mod.add(ui.button_row(self.btn_timeout, self.btn_ban, self.btn_unban))
        self.lbl_mod = ui.status_text()
        self.lbl_mod.setWordWrap(True)
        mod.add(self.lbl_mod)

        lay.addLayout(ui.columns([acc, write], [mod], stretches=[2, 3]))
        self._sync()
        return body

    def _sync(self):
        if not hasattr(self, "btn_connect"):
            return
        on = self.account.connected
        self.btn_connect.setText("Volver a conectar" if on else "Conectar")
        self.btn_disconnect.setVisible(on)
        if on and not self.lbl_account.text():
            ui.set_status_text(self.lbl_account, "ok", f"○ Conectado como {self.account.name or 'tu cuenta'}.")
        ready = on and bool(self.broadcaster_id)
        self.inp_msg.setEnabled(ready)
        self.btn_send.setEnabled(ready)
        picked = self.list_chat.currentItem() is not None
        for b in (self.btn_timeout, self.btn_ban, self.btn_unban):
            b.setEnabled(ready and picked)
        if on and not self.broadcaster_id:
            ui.set_status_text(self.lbl_send, "idle", "Esperando a que el MultiChat conecte con tu canal de Kick…")
        elif not on:
            ui.set_status_text(self.lbl_send, "idle", "Conectá la cuenta para escribir y moderar.")
        elif self.lbl_send.property("state") == "idle":
            ui.set_status_text(self.lbl_send, "idle", "")

    # --- Cuenta ---
    def _connect(self):
        try:
            self.account.set_client(self.inp_id.text(), self.inp_secret.text())
        except KickError as e:
            ui.set_status_text(self.lbl_account, "warn", str(e))
            return
        self.btn_connect.setEnabled(False)
        ui.set_status_text(self.lbl_account, "idle", "Se abrió el navegador: dale permiso a la app en Kick…")

        def done(result):
            self.btn_connect.setEnabled(True)
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_account, "error", f"× {result}")
            else:
                ui.set_status_text(self.lbl_account, "ok", f"○ Conectado como {result or 'tu cuenta'}.")
            self._sync()
        self._run(self.account.authorize, done)

    def _disconnect(self):
        self.account.disconnect()
        ui.set_status_text(self.lbl_account, "idle", "Cuenta desconectada.")
        self._sync()

    # --- Chat ---
    @Slot(dict)
    def _on_status(self, status):
        if status.get("kickUserId"):
            self.broadcaster_id = status["kickUserId"]
        self._sync()

    @Slot(dict)
    def _on_chat(self, msg):
        if msg.get("platform") != "kick" or not msg.get("userId") or not hasattr(self, "list_chat"):
            return
        item = QListWidgetItem(f"{msg.get('username', '')}: {msg.get('message', '')}")
        item.setData(Qt.UserRole, (msg.get("userId"), msg.get("username", "")))
        self.list_chat.addItem(item)
        while self.list_chat.count() > KEEP:
            self.list_chat.takeItem(0)
        if self.list_chat.currentItem() is None:
            self.list_chat.scrollToBottom()

    def _send(self):
        text = self.inp_msg.text().strip()
        if not text or not self.btn_send.isEnabled():
            return
        self.btn_send.setEnabled(False)

        def done(result):
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_send, "error", f"× {result}")
            else:
                self.inp_msg.clear()
                ui.set_status_text(self.lbl_send, "ok", "○ Enviado.")
            self._sync()
        self._run(lambda: self.account.send(self.broadcaster_id, text), done)

    # --- Moderar ---
    def _picked(self):
        item = self.list_chat.currentItem()
        return item.data(Qt.UserRole) if item else (None, "")

    def _moderate(self, minutes):
        user_id, name = self._picked()
        if not user_id:
            return
        if minutes is None:
            answer = QMessageBox.question(self.hub, "Banear", f"¿Banear a {name} del chat de Kick? "
                                          "No va a poder escribir hasta que le quites el ban.")
            if answer != QMessageBox.Yes:
                return
        what = f"{name} suspendido por {minutes} min." if minutes else f"{name} baneado."

        def done(result):
            failed = isinstance(result, Exception)
            ui.set_status_text(self.lbl_mod, "error" if failed else "ok", f"× {result}" if failed else f"○ {what}")
        self._run(lambda: self.account.ban(self.broadcaster_id, user_id, minutes), done)

    def _unban(self):
        user_id, name = self._picked()
        if not user_id:
            return

        def done(result):
            failed = isinstance(result, Exception)
            ui.set_status_text(self.lbl_mod, "error" if failed else "ok",
                               f"× {result}" if failed else f"○ A {name} se le quitó el ban.")
        self._run(lambda: self.account.unban(self.broadcaster_id, user_id), done)
