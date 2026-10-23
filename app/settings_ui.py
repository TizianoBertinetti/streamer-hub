"""Página de Ajustes: perfil de Kick, apariencia, copia de seguridad y puertos locales.

Antes vivía en streamer_hub.pyw.
"""
import os
import time

from PySide6.QtCore import QTimer, QObject, QUrl
from PySide6.QtGui import QDesktopServices, QPixmap
from PySide6.QtWidgets import QCheckBox, QComboBox, QLineEdit, QGridLayout, QSpinBox, QFileDialog, QMessageBox

from backup import export_backup, import_backup, read_backup
from hub_server import (
    TOOLS,
    tool_url,
    BASE_DIR,
    PORTS,
    read_config,
    port_is_free,
    obs_url,
    KickFetchThread,
)
import startup
import ui_kit as ui
from ui_theme import theme



TEXT_SCALES = ((0.9, "Más chico"), (1.0, "Normal"), (1.15, "Grande"), (1.3, "Muy grande"))


def profile_error_text(err) -> str:
    """El error de buscar el perfil de Kick, en palabras (U-23: antes se mostraba la excepción cruda)."""
    text = str(err).lower()
    if "404" in text:
        return "No existe un canal de Kick con ese nombre. Revisá cómo está escrito."
    if any(code in text for code in ("403", "429", "503")):
        return "Kick no dejó buscar el perfil en este momento. Probá de nuevo en un rato."
    if any(k in text for k in ("timed out", "timeout", "getaddrinfo", "urlopen error", "connection")):
        return "No hay conexión con Kick. Revisá internet y probá de nuevo."
    return "No se pudo buscar el perfil de Kick. Probá de nuevo en un rato."

class SettingsUI(QObject):
    """Página de Ajustes: perfil de Kick, apariencia, copia de seguridad y puertos locales. `hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub

    def create_settings_page(self):
        body, lay = ui.page_body()

        profile = ui.Panel("Perfil de Kick")
        profile.add(ui.label("Tu usuario de Kick: el mismo con el que se conecta el Chat. Se usa también para "
                             "la foto y el nombre de la barra lateral.", "muted", wrap=True))
        self.input_userid = QLineEdit()
        self.input_userid.setPlaceholderText("ej.: uplifto")
        # Un solo usuario de Kick (U-09): si todavía no se buscó el perfil, el del Chat
        saved_user = self.hub.settings.get("kick_profile", "") or read_config().get("kickUsername", "")
        if saved_user:
            self.input_userid.setText(saved_user)
            QTimer.singleShot(500, self.fetch_kick_profile)
        self.btn_search = ui.button("Buscar", "primary", on_click=self.fetch_kick_profile)
        self.input_userid.returnPressed.connect(self.fetch_kick_profile)
        profile.add(ui.inline(self.input_userid, self.btn_search, spacing=6, stretch_end=False))
        self.lbl_status = ui.status_text()
        profile.add(self.lbl_status)

        appearance = ui.Panel("Apariencia")
        appearance.add(ui.label("Claro: papel y tinta. Oscuro: laca negra y bermellón.", "muted", wrap=True))
        appearance.add(ui.inline(ui.field_label("Tema"), self.hub.theme_selector()))
        # Accesibilidad (U-05): agranda todo el texto de la app
        self.cmb_text = QComboBox()
        for scale, name in TEXT_SCALES:
            self.cmb_text.addItem(name, scale)
        current = float(self.hub.settings.get("text_scale", 1.0) or 1.0)
        self.cmb_text.setCurrentIndex(min(range(len(TEXT_SCALES)), key=lambda i: abs(TEXT_SCALES[i][0] - current)))
        self.cmb_text.currentIndexChanged.connect(self._set_text_scale)
        appearance.add(ui.inline(ui.field_label("Tamaño del texto"), self.cmb_text))
        self.lbl_text_scale = ui.status_text()
        appearance.add(self.lbl_text_scale)

        boot = ui.Panel("Inicio y bandeja")
        self.chk_autostart = QCheckBox("Abrir Streamer Hub al iniciar Windows")
        self.chk_autostart.setChecked(startup.is_enabled())
        self.chk_autostart.toggled.connect(self.set_autostart)
        chk_min = QCheckBox("Arrancar minimizada")
        chk_min.setChecked(bool(self.hub.settings.get("start_minimized", False)))
        chk_min.toggled.connect(lambda v: self._set_flag("start_minimized", v))
        chk_tray = QCheckBox("Al minimizar, ir a la bandeja (al lado del reloj)")
        chk_tray.setChecked(bool(self.hub.settings.get("tray", False)))
        chk_tray.toggled.connect(lambda v: (self._set_flag("tray", v), self.hub.sync_tray()))
        for chk in (self.chk_autostart, chk_min, chk_tray):
            boot.add(chk)
        self.lbl_boot = ui.status_text()
        boot.add(self.lbl_boot)
        boot.add(ui.note("En la bandeja la app sigue andando (chat, alertas, hotkeys del Deck): doble clic en el "
                         "ícono para volver a verla, clic derecho para salir."))

        backup = ui.Panel("Copia de seguridad")
        backup.add(ui.label("Guarda en un .zip tus ajustes de todas las herramientas, los usuarios de cada "
                            "plataforma, los emotes de 7TV y los sonidos e imágenes propios de las alertas. "
                            "Sirve para no perderlos o para pasarlos a otra PC.", "muted", wrap=True))
        backup.add(ui.button_row(
            ui.button("Exportar…", "primary", on_click=self.export_settings_backup),
            ui.button("Importar…", on_click=self.import_settings_backup),
        ))
        self.lbl_backup_status = ui.status_text()
        backup.add(self.lbl_backup_status)
        backup.add(ui.note("La copia no lleva tus claves (OBS, IA), pero sí los puntos de tus espectadores: "
                           "guardala en un lugar privado. Al importar, lo que había antes queda en _archive."))
        backup.add(ui.button_row(ui.button("Qué datos guarda la app", "ghost", "small",
                                           on_click=lambda: QDesktopServices.openUrl(QUrl.fromLocalFile(
                                               os.path.join(BASE_DIR, "POLITICA_DE_DATOS.md"))))))

        lay.addLayout(ui.columns([profile, appearance], [boot, backup]))
        # Los links para OBS necesitan ancho: el panel de puertos va abajo, a lo ancho
        lay.addWidget(self.create_ports_window())
        lay.addStretch(1)
        return body

    def _set_flag(self, key, value):
        self.hub.settings[key] = bool(value)
        self.hub.schedule_settings_save()

    def set_autostart(self, on):
        if startup.set_enabled(on):
            ui.set_status_text(self.lbl_boot, "ok", "○ Se va a abrir sola con Windows." if on
                               else "○ Ya no se abre con Windows.")
        else:
            ui.set_status_text(self.lbl_boot, "error", "× Windows no dejó cambiar el inicio automático.")
            self.chk_autostart.blockSignals(True)
            self.chk_autostart.setChecked(startup.is_enabled())
            self.chk_autostart.blockSignals(False)

    def export_settings_backup(self):
        name = f"streamer-hub-ajustes-{time.strftime('%Y%m%d')}.zip"
        path, _ = QFileDialog.getSaveFileName(self.hub, "Exportar ajustes", os.path.join(os.path.expanduser("~"), name),
                                              "Copia de Streamer Hub (*.zip)")
        if not path:
            return
        try:
            files = export_backup(path, BASE_DIR, settings=self.hub.settings)
        except OSError as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× No se pudo guardar la copia: {e}")
            return
        ui.set_status_text(self.lbl_backup_status, "ok",
                           f"○ Copia guardada ({len(files)} archivos): {os.path.basename(path)}")

    def import_settings_backup(self):
        path, _ = QFileDialog.getOpenFileName(self.hub, "Importar ajustes", os.path.expanduser("~"),
                                              "Copia de Streamer Hub (*.zip)")
        if not path:
            return
        try:
            manifest = read_backup(path)
        except ValueError as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× {e}")
            return
        answer = QMessageBox.question(
            self.hub, "Importar ajustes",
            f"Se van a reemplazar tus ajustes por los de la copia del {manifest.get('created', '?')} "
            f"({len(manifest['files'])} archivos).\n\nLo que tenés ahora queda guardado en la carpeta "
            "_archive. La app se va a cerrar para aplicarlos: después abrila de nuevo.")
        if answer != QMessageBox.Yes:
            return
        self.hub._settings_save_timer.stop()
        try:
            import_backup(path, BASE_DIR)
        except (OSError, ValueError) as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× No se pudo importar: {e}")
            return
        self._settings_imported = True
        QMessageBox.information(self.hub, "Ajustes importados", "Listo. Abrí la app de nuevo para usarlos.")
        self.hub.close()

    def create_ports_window(self):
        """Un puerto por herramienta con fuente de navegador (las de backend/tools.json)."""
        panel = ui.Panel("Puertos y fuentes para OBS")
        panel.add(ui.label("Agregá cada link en OBS como Fuente de navegador. Cada herramienta usa su propio "
                           "puerto local: si cambiás uno, el link se actualiza solo, pero hay que cambiarlo "
                           "también en OBS.", "muted", wrap=True))

        grid = QGridLayout()
        grid.setHorizontalSpacing(14)
        grid.setVerticalSpacing(8)
        grid.setColumnStretch(2, 1)
        self.port_spins = {}
        for row, (tool_id, tool) in enumerate(TOOLS.items()):
            grid.addWidget(ui.field_label(tool['name']), row, 0)
            spin = QSpinBox()
            spin.setRange(1024, 65535)
            spin.setValue(PORTS[tool_id])
            spin.setMinimumWidth(96)
            self.port_spins[tool_id] = spin
            grid.addWidget(spin, row, 1)
            grid.addWidget(self.hub.obs_link(tool_id), row, 2)
        panel.add(grid)

        panel.add(ui.button_row(
            ui.button("Guardar y reiniciar servidor", "primary", on_click=self.save_ports),
            ui.button("Restaurar predeterminados", on_click=self.reset_ports),
        ))

        self.lbl_ports_status = ui.status_text()
        panel.add(self.lbl_ports_status)
        return panel

    def reset_ports(self):
        for tool_id, spin in self.port_spins.items():
            spin.setValue(TOOLS[tool_id]["defaultPort"])

    def save_ports(self):
        new_ports = {tool_id: spin.value() for tool_id, spin in self.port_spins.items()}

        seen = {}
        for tool_id, port in new_ports.items():
            if port in seen:
                ui.set_status_text(self.lbl_ports_status, "error",
                    f"{TOOLS[tool_id]['name']} y {TOOLS[seen[port]]['name']} no pueden usar el mismo puerto ({port}).")
                return
            seen[port] = tool_id

        if new_ports == PORTS:
            ui.set_status_text(self.lbl_ports_status, "idle", "Los puertos no cambiaron.")
            return

        # Los puertos que ya usa nuestro servidor se liberan al reiniciarlo; el resto tiene que estar libre
        busy = [p for p in new_ports.values() if p not in PORTS.values() and not port_is_free(p)]
        if busy:
            ui.set_status_text(self.lbl_ports_status, "error",
                f"Otro programa está usando el puerto {', '.join(map(str, busy))}. Elegí otro.")
            return

        data = read_config()
        data["ports"] = new_ports
        PORTS.update(new_ports)

        for tool_id, fields in self.hub.obs_link_fields.items():
            for field, path in fields:
                field.setText(tool_url(tool_id, path) if path else obs_url(tool_id))
        self.hub.lbl_ports_summary.setText(self.hub.ports_summary())

        ui.set_status_text(self.lbl_ports_status, "ok", "Puertos guardados. Reiniciando el servidor…")
        # Los puertos se escriben con Node parado: si no, al guardar cualquier otra cosa los pisaría (A-3)
        self.hub.server.restart_with_config(data)

    def _set_text_scale(self, _index):
        scale = self.cmb_text.currentData()
        self.hub.settings["text_scale"] = scale
        self.hub.schedule_settings_save()
        theme.set_text_scale(scale)
        ui.set_status_text(self.lbl_text_scale, "ok", "○ Listo. Algunos títulos se agrandan del todo al reiniciar la app.")

    def use_kick_username(self, username):
        """Cambió el usuario de Kick en el Chat: el perfil sigue al mismo (U-09)."""
        if hasattr(self, "input_userid") and self.input_userid.text().strip().lower() != username.lower():
            self.input_userid.setText(username)
            self.fetch_kick_profile()

    def fetch_kick_profile(self):
        username = self.input_userid.text().strip()
        if not username:
            ui.set_status_text(self.lbl_status, "warn", "Ingresá un usuario.")
            return
        ui.set_status_text(self.lbl_status, "idle", f"Buscando a «{username}» en Kick…")
        self.btn_search.setEnabled(False)

        self.fetch_thread = KickFetchThread(username)
        self.fetch_thread.finished.connect(self.on_profile_fetched)
        self.fetch_thread.error.connect(self.on_profile_error)
        self.fetch_thread.start()

    def on_profile_fetched(self, data):
        self.btn_search.setEnabled(True)
        username = data.get('username', 'Desconocido')
        if username != 'Desconocido':
            self.hub.settings["kick_profile"] = username
            self.hub.schedule_settings_save()
            self.hub.multichat_ui.use_kick_username(username)   # que el Chat use el mismo
        img_bytes = data.get('image_bytes', b'')

        self.hub.lbl_name.setText(username)
        self.hub.lbl_handle.setText(f"@{username.lower()}")
        self.hub.avatar.set_initial(username)
        ui.set_status_text(self.lbl_status, "ok", f"Perfil de {username} vinculado.")

        pixmap = QPixmap()
        if img_bytes and pixmap.loadFromData(img_bytes):
            self.hub.avatar.set_image(pixmap)
        else:
            self.hub.avatar.set_image(None)

    def on_profile_error(self, err):
        self.btn_search.setEnabled(True)
        ui.set_status_text(self.lbl_status, "error", profile_error_text(err))
        self.lbl_status.setToolTip(str(err))   # el detalle técnico, por si hace falta
