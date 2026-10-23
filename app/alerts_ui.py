"""Pestaña Personalización de Alertas: cómo se ve la tarjeta y cada tipo de evento.

El overlay vive en backend/public_alerts/ y lee esto de hub_settings.json -> alerts (y en caliente
con "update_alerts_config"). Los sonidos e imágenes propios se copian a
backend/public_alerts/custom/ y se guardan como "custom/<archivo>".
"""

from __future__ import annotations

import os
import re
import shutil
import time

from PySide6.QtCore import QObject, Qt, QUrl
from PySide6.QtGui import QColor, QIcon, QPixmap
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QSlider,
    QSpinBox,
)

import ui_kit as ui
from hub_server import obs_url, sio
from ui_theme import theme
from hub_paths import ROOT

CUSTOM_DIR = os.path.join(ROOT, "backend", "public_alerts", "custom")
MAX_FILE_MB = 15
SOUND_EXT = (".wav", ".mp3", ".ogg")
IMAGE_EXT = (".png", ".jpg", ".jpeg", ".gif", ".webp")

# Tipo -> (nombre, sello y color por defecto). Mismos valores que backend/public_alerts/script.js
TYPES = [
    ("follow", "Follow", "F", "ai"),
    ("sub", "Suscripción", "S", "shu"),
    ("resub", "Resub", "R", "beni"),
    ("gift", "Regalo", "G", "kin"),
    ("bits", "Bits", "B", "tokiwa"),
    ("donation", "Donación (Super Chat)", "D", "murasaki"),
    ("raid", "Raid", "A", "shu"),
    ("other", "Otros / canjes", "i", "sumi"),
]
TYPE_NAMES = {k: n for k, n, _, _ in TYPES}
# Colores tradicionales del overlay (son datos de la tarjeta de OBS, no de la interfaz)
COLORS = [
    ("shu", "Bermellón", "#C8402B"),
    ("beni", "Carmín", "#9E311E"),
    ("ai", "Índigo", "#2D4C74"),
    ("tokiwa", "Verde pino", "#2E6B45"),
    ("kin", "Oro", "#A8741A"),
    ("murasaki", "Violeta", "#5E4A86"),
    ("sumi", "Tinta", "#23211D"),
]
WITH_MIN = {"gift": "regalos", "bits": "bits", "donation": ""}   # unidad del mínimo
EXAMPLES = {
    "follow": "¡Bienvenido a la familia, {user}!",
    "sub": "¡Gracias {user} por suscribirte!",
    "resub": "¡{amount} meses bancando el canal!",
    "gift": "¡{user} regaló {amount} subs!",
    "bits": "¡{amount} bits de {user}!",
    "donation": "¡{user} donó {amount}!",
    "raid": "¡Llegan {amount} espectadores de {user}!",
    "other": "¡Gracias {user}!",
}


def sample_event(etype, platform="twitch", user="ViewerEstrella", amount=5, message=""):
    """Evento de prueba con datos creíbles para cada tipo."""
    plat = {"tiktok": "TikTok", "youtube": "YouTube"}.get(platform, platform.capitalize())
    event = {"type": etype, "platform": platform, "username": user, "amount": amount, "imageUrl": "",
             "message": message}
    if etype == "sub":
        event["title"] = f"¡Se suscribió en {plat}!"
    elif etype == "resub":
        event["title"] = f"¡{amount} meses de suscripción!"
        event["message"] = message or "¡Feliz de seguir acá!"
    elif etype == "follow":
        event["title"] = f"¡Nuevo follow en {plat}!"
    elif etype == "gift":
        event["title"] = f"¡Regaló {amount} suscripciones a la comunidad!"
    elif etype == "bits":
        event["amount"] = amount * 100
        event["title"] = f"¡Envió {amount * 100} bits!"
        event["message"] = message or "Para el próximo juego"
    elif etype == "donation":
        event.update(platform="youtube", amount=amount * 1000, amountText=f"ARS {amount * 1000:,}".replace(",", "."),
                     title="¡Envió un Super Chat!")
        event["message"] = message or "¡Gracias por el stream!"
    elif etype == "raid":
        event["amount"] = amount * 10
        event["title"] = f"¡Raid de {amount * 10} espectadores!"
    else:
        event["title"] = "¡Canjeó una recompensa!"
    return event


def copy_custom_file(path, prefix):
    """Copia un sonido o imagen a custom/ y devuelve "custom/<archivo>" (o lanza ValueError)."""
    if os.path.getsize(path) > MAX_FILE_MB * 1024 * 1024:
        raise ValueError(f"El archivo pesa más de {MAX_FILE_MB} MB.")
    base, ext = os.path.splitext(os.path.basename(path))
    safe = re.sub(r"[^A-Za-z0-9_-]+", "_", base).strip("_")[:40] or "archivo"
    name = f"{prefix}_{safe}{ext.lower()}"
    os.makedirs(CUSTOM_DIR, exist_ok=True)
    shutil.copyfile(path, os.path.join(CUSTOM_DIR, name))
    return f"custom/{name}"


class AlertsUI(QObject):
    """Arma la pestaña Personalización. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.cfg = hub.settings["alerts"]
        self._loading = False

    # --- Guardar y avisar al overlay ---
    def save(self, key=None, value=None):
        if key is not None:
            self.cfg[key] = value
        self.hub.schedule_settings_save()
        self.hub.emit_socket("update_alerts_config", self.cfg)

    def save_type(self, group, etype, value):
        self.cfg.setdefault(group, {})[etype] = value
        self.save()

    def send_test(self, event):
        if not self.hub.socket_connected():
            return False
        # Se registra en Actividad cuando vuelve del servidor, como cualquier alerta
        self.hub.emit_socket("test_stream_event", event)
        return True

    # ------------------------------------------------------------------
    def create_custom_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()
        preview = self._custom_preview_panel()
        card = self._custom_card_panel(cfg)
        per = self._custom_types_panel()

        lay.addWidget(preview)
        lay.addLayout(ui.columns([card], [per], stretches=[1, 1]))
        self.list_types.setCurrentRow(1)
        return body

    def _custom_card_panel(self, cfg):
        card = ui.Panel("Tarjeta")
        form = ui.FormGrid()
        style = ui.Segmented([("washi", "Papel"), ("urushi", "Laca")], cfg.get("style", "washi"))
        style.changed.connect(lambda v: self.save("style", v))
        form.add_row("Estilo", style)
        anim = ui.Segmented([("stamp", "Sellado"), ("fade", "Aparece"), ("slide", "De costado")],
                            cfg.get("animation", "stamp"))
        anim.changed.connect(lambda v: self.save("animation", v))
        form.add_row("Animación", anim)
        cmb_pos = QComboBox()
        for key, name in (("top", "Arriba"), ("center", "Centro"), ("bottom", "Abajo")):
            cmb_pos.addItem(name, key)
        cmb_pos.setCurrentIndex(max(0, cmb_pos.findData(cfg.get("position", "top"))))
        cmb_pos.currentIndexChanged.connect(lambda _: self.save("position", cmb_pos.currentData()))
        form.add_row("Posición", cmb_pos)
        sp_scale = QSpinBox()
        sp_scale.setRange(50, 200)
        sp_scale.setSingleStep(10)
        sp_scale.setSuffix(" %")
        sp_scale.setValue(int(cfg.get("scale", 100)))
        sp_scale.valueChanged.connect(lambda v: self.save("scale", v))
        form.add_row("Tamaño", sp_scale)
        inp_sig = QLineEdit(cfg.get("signature", ""))
        inp_sig.setPlaceholderText(f"ej.: {self.hub.settings.get('kick_profile') or 'tu canal'}")
        inp_sig.editingFinished.connect(lambda: self.save("signature", inp_sig.text().strip()))
        form.add_row("Firma del canal", inp_sig)
        for key, text in (("show_message", "Mostrar lo que escribió el usuario (resub, bits, Super Chat)"),
                          ("show_footer", "Mostrar el pie con la firma y la hora")):
            cb = QCheckBox(text)
            cb.setChecked(bool(cfg.get(key, True)))
            cb.toggled.connect(lambda v, k=key: self.save(k, v))
            form.add_full(cb)
        form.add_spacing(2)
        self.lbl_general_sound = ui.label("", "muted")
        form.add_row("Sonido general", ui.inline(
            self.lbl_general_sound,
            ui.button("Elegir…", "ghost", "small", on_click=self._pick_general_sound),
            ui.button("Original", "ghost", "small", on_click=lambda: self._set_general_sound("alert.wav")),
            spacing=6))
        card.add(form)
        self._refresh_general_sound()
        return card

    def _custom_types_panel(self):
        per = ui.Panel("Cada tipo de evento")
        self.list_types = QListWidget()
        self.list_types.setFixedWidth(190)
        self.list_types.setSelectionMode(QAbstractItemView.SingleSelection)
        for key, name, _, _ in TYPES:
            item = QListWidgetItem(name)
            item.setData(Qt.UserRole, key)
            self.list_types.addItem(item)
        self.list_types.currentRowChanged.connect(lambda _: self._load_type())

        editor = ui.FormGrid()
        self.cb_type_on = QCheckBox("Mostrar este tipo de alerta")
        self.cb_type_on.toggled.connect(lambda v: self._on_edit("types", v))
        editor.add_full(self.cb_type_on)
        self.inp_seal = QLineEdit()
        self.inp_seal.setMaxLength(2)
        self.inp_seal.setFixedWidth(52)
        self.inp_seal.setAlignment(Qt.AlignCenter)
        self.inp_seal.setFont(theme.font("jp", 16))
        self.inp_seal.setToolTip("Uno o dos caracteres: kanji, kana o una letra")
        self.inp_seal.editingFinished.connect(lambda: self._on_edit("seals", self.inp_seal.text().strip()))
        self.cmb_color = QComboBox()
        for key, name, hexcolor in COLORS:
            pix = QPixmap(14, 14)
            pix.fill(QColor(hexcolor))
            self.cmb_color.addItem(QIcon(pix), name, key)
        self.cmb_color.currentIndexChanged.connect(lambda _: self._on_edit("colors", self.cmb_color.currentData()))
        editor.add_row("Sello y color", ui.inline(self.inp_seal, self.cmb_color, spacing=8))
        self.inp_text = QLineEdit()
        self.inp_text.editingFinished.connect(lambda: self._on_edit("texts", self.inp_text.text().strip()))
        editor.add_row("Mensaje", self.inp_text)
        editor.add_full(ui.note("Variables: {user}, {amount}, {platform} y {message}. Vacío = el texto del evento."))

        self.cmb_sound = QComboBox()
        self.cmb_sound.currentIndexChanged.connect(lambda _: self._on_sound_combo())
        editor.add_row("Sonido", ui.inline(self.cmb_sound, ui.button("Elegir…", "ghost", "small",
                                                                     on_click=self._pick_sound),
                                           spacing=6, stretch_end=False))
        self.inp_image = QLineEdit()
        self.inp_image.setPlaceholderText("el sello")
        self.inp_image.setToolTip("Un archivo elegido o un link https:// a una imagen o GIF")
        self.inp_image.editingFinished.connect(self._on_image_text)
        editor.add_row("Imagen o GIF", ui.inline(
            self.inp_image,
            ui.button("Elegir…", "ghost", "small", on_click=self._pick_image),
            ui.button("Quitar", "ghost", "small", on_click=lambda: (self.inp_image.clear(), self._on_image_text())),
            spacing=6, stretch_end=False))
        self.sp_duration = QSpinBox()
        self.sp_duration.setRange(0, 60)
        self.sp_duration.setSuffix(" s")
        self.sp_duration.setSpecialValueText("La general")
        self.sp_duration.valueChanged.connect(lambda v: self._on_edit("durations", v))
        editor.add_row("Duración", self.sp_duration)
        self.sp_min = QSpinBox()
        self.sp_min.setRange(1, 1000000)
        self.sp_min.valueChanged.connect(lambda v: self._on_edit("mins", v))
        editor.add_row("Mínimo", self.sp_min)
        self.lbl_type_status = ui.status_text()
        editor.add_full(ui.button_row(ui.button("Probar este tipo", "primary", on_click=self._test_type)))
        editor.add_full(self.lbl_type_status)

        row = ui.inline(self.list_types, spacing=16, stretch_end=False)
        row.addLayout(ui.column(editor), 1)
        per.add(row)
        return per

    def _custom_preview_panel(self):
        preview = ui.Panel("Vista previa")
        self.view = self.hub.make_preview_view(autoplay=True)
        # Arriba y a todo el ancho: el overlay es apaisado (16:9); en una columna quedaba angosto (U-14)
        self.view.setMinimumHeight(380)
        self.hub.register_preview(self.view, "alerts")
        preview.add(self.hub.preview_frame(self.view), 1)
        preview.add(ui.note("Es el mismo overlay de OBS, con sonido. «Probar este tipo» manda una alerta "
                            "de ejemplo a OBS y a esta vista."))
        return preview

    # --- Editor por tipo ---
    def _type(self):
        item = self.list_types.currentItem()
        return item.data(Qt.UserRole) if item else "sub"

    def _defaults(self, etype):
        return next((seal, color) for k, _, seal, color in TYPES if k == etype)

    def _load_type(self):
        etype = self._type()
        cfg = self.cfg
        seal, color = self._defaults(etype)
        self._loading = True
        self.cb_type_on.setChecked(bool(cfg.get("types", {}).get(etype, True)))
        self.inp_seal.setText(cfg.get("seals", {}).get(etype) or seal)
        self.cmb_color.setCurrentIndex(max(0, self.cmb_color.findData(cfg.get("colors", {}).get(etype) or color)))
        self.inp_text.setText(cfg.get("texts", {}).get(etype, ""))
        self.inp_text.setPlaceholderText(f"ej.: {EXAMPLES[etype]}")
        self._fill_sound_combo(cfg.get("sounds", {}).get(etype, ""))
        self.inp_image.setText(cfg.get("images", {}).get(etype, ""))
        self.sp_duration.setValue(int(cfg.get("durations", {}).get(etype, 0) or 0))
        has_min = etype in WITH_MIN
        self.sp_min.setEnabled(has_min)
        legacy = {"gift": "min_gift_amount", "bits": "min_bits_amount"}.get(etype)
        current_min = cfg.get("mins", {}).get(etype) or (cfg.get(legacy, 1) if legacy else 1)
        self.sp_min.setValue(int(current_min) if has_min else 1)
        self.sp_min.setSuffix(f" {WITH_MIN[etype]}" if has_min and WITH_MIN[etype] else "")
        self.sp_min.setSpecialValueText("" if has_min else "No aplica")
        if not has_min:
            self.sp_min.setValue(self.sp_min.minimum())
        ui.set_status_text(self.lbl_type_status, "idle", "")
        self._loading = False

    def _on_edit(self, group, value):
        if self._loading:
            return
        etype = self._type()
        if group == "seals":
            value = value or self._defaults(etype)[0]
            self.inp_seal.setText(value)
        self.save_type(group, etype, value)
        if group == "mins" and etype in ("gift", "bits"):
            self.cfg["min_gift_amount" if etype == "gift" else "min_bits_amount"] = value

    def _fill_sound_combo(self, current):
        self.cmb_sound.blockSignals(True)
        self.cmb_sound.clear()
        self.cmb_sound.addItem("El sonido general", "")
        self.cmb_sound.addItem("Sin sonido", "none")
        files = sorted(f for f in (os.listdir(CUSTOM_DIR) if os.path.isdir(CUSTOM_DIR) else [])
                       if f.lower().endswith(SOUND_EXT))
        for f in files:
            self.cmb_sound.addItem(f, f"custom/{f}")
        idx = self.cmb_sound.findData(current)
        if idx < 0 and current:
            self.cmb_sound.addItem(current, current)
            idx = self.cmb_sound.count() - 1
        self.cmb_sound.setCurrentIndex(max(0, idx))
        self.cmb_sound.blockSignals(False)

    def _on_sound_combo(self):
        self._on_edit("sounds", self.cmb_sound.currentData())

    def _pick_file(self, title, exts):
        pattern = " ".join(f"*{e}" for e in exts)
        path, _ = QFileDialog.getOpenFileName(self.hub, title, "", f"Archivos ({pattern})")
        return path

    def _pick_sound(self):
        path = self._pick_file("Elegir sonido", SOUND_EXT)
        if not path:
            return
        try:
            value = copy_custom_file(path, f"sonido_{self._type()}")
        except (OSError, ValueError) as e:
            ui.set_status_text(self.lbl_type_status, "error", str(e))
            return
        self._fill_sound_combo(value)
        self._on_edit("sounds", value)
        ui.set_status_text(self.lbl_type_status, "ok", "Sonido copiado.")

    def _pick_image(self):
        path = self._pick_file("Elegir imagen o GIF", IMAGE_EXT)
        if not path:
            return
        try:
            value = copy_custom_file(path, f"imagen_{self._type()}")
        except (OSError, ValueError) as e:
            ui.set_status_text(self.lbl_type_status, "error", str(e))
            return
        self.inp_image.setText(value)
        self._on_image_text()
        ui.set_status_text(self.lbl_type_status, "ok", "Imagen copiada.")

    def _on_image_text(self):
        value = self.inp_image.text().strip()
        if value and not (value.startswith("custom/") or value.startswith("https://")):
            ui.set_status_text(self.lbl_type_status, "warn", "La imagen tiene que ser un archivo elegido o un link https://.")
            return
        self._on_edit("images", value)

    def _test_type(self):
        etype = self._type()
        if self.send_test(sample_event(etype)):
            ui.set_status_text(self.lbl_type_status, "ok", f"Alerta de {TYPE_NAMES[etype].lower()} enviada.")
        else:
            ui.set_status_text(self.lbl_type_status, "warn", "El servidor no está conectado.")

    # --- Sonido general ---
    def _refresh_general_sound(self):
        current = self.cfg.get("sound_file", "alert.wav")
        self.lbl_general_sound.setText("alert.wav (original)" if current == "alert.wav" else current.split("/")[-1])

    def _set_general_sound(self, value):
        self.save("sound_file", value)
        self._refresh_general_sound()

    def _pick_general_sound(self):
        path = self._pick_file("Elegir sonido general", SOUND_EXT)
        if not path:
            return
        try:
            self._set_general_sound(copy_custom_file(path, "sonido_general"))
        except (OSError, ValueError) as e:
            self.lbl_general_sound.setText(str(e))

    # --- Panel, vista previa e información ---
    def create_alerts_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué es")
        doc.paragraph("Una fuente de navegador animada para OBS que muestra en pantalla los eventos en vivo "
                      "de Twitch, TikTok, Kick y YouTube.")
        doc.heading("Cómo se usa en OBS")
        doc.steps([
            "Agregá una *Fuente de navegador* en tu escena de OBS.",
            "Pegá el link que aparece en el **Panel** de Alertas.",
            "Resolución recomendada: **1920×1080** (o el tamaño de tu lienzo).",
            "Tildá *Controlar audio a través de OBS* para escuchar los efectos de sonido.",
        ])
        doc.heading("Características")
        doc.bullets([
            "**Cola:** las alertas salen de a una, sin superponerse en pantalla.",
            "**Por tipo** (follow, sub, resub, regalo, bits, donación, raid y otros): mostrar u ocultar, "
            "sello, color, mensaje propio, sonido, imagen o GIF en lugar del sello, duración y mínimo.",
            "**Tarjeta:** papel o laca, animación, posición, tamaño, firma del canal y pie.",
            "**Mensaje del usuario:** lo que escribe en un resub, en los bits o en un Super Chat.",
            "**Regalos masivos de Twitch:** sale una sola alerta con el total, no una por sub.",
            "**Sincronización:** los cambios de la app llegan a OBS al instante, sin recargar.",
        ])
        doc.heading("Mensajes propios")
        doc.paragraph("En **Personalización** podés escribir el mensaje de cada tipo con variables: "
                      "`{user}` (quién), `{amount}` (cantidad o monto), `{platform}` y `{message}` "
                      "(lo que escribió). Los sonidos e imágenes que elijas se copian a la carpeta del "
                      "overlay, así OBS los encuentra.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def _save_alert_setting(self, key, val):
        self.hub.settings["alerts"][key] = val
        self.hub.schedule_settings_save()
        if sio.connected:
            sio.emit('update_alerts_config', self.hub.settings["alerts"])

    def _save_plat_toggle(self, pkey, val):
        self.hub.settings["alerts"].setdefault("platforms", {})[pkey] = val
        self.hub.schedule_settings_save()
        if sio.connected:
            sio.emit('update_alerts_config', self.hub.settings["alerts"])

    def create_alerts_dash(self):
        cfg = self.hub.settings["alerts"]
        body, lay = ui.page_body()
        general = self._dash_general_panel(cfg)
        plats = self._dash_platforms_panel(cfg)
        obs = self._dash_obs_panel()
        test = self._dash_test_panel()
        activity = self._dash_activity_panel()

        lay.addLayout(ui.columns([general, plats, obs], [test, activity]))
        lay.addStretch(1)
        return body

    def _dash_general_panel(self, cfg):
        general = ui.Panel("Configuración general")
        form = ui.FormGrid()

        self.cb_alerts_enabled = QCheckBox("Overlay de alertas habilitado")
        self.cb_alerts_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_alerts_enabled.toggled.connect(lambda v: (
            self._save_alert_setting("enabled", v),
            self.hub.deck_controller._notify_toggle_changed("alerts.enabled", v),
            self.hub.update_deck_grid_states()
        ))
        form.add_full(self.cb_alerts_enabled)
        form.add_spacing(2)

        sp_duration = QSpinBox()
        sp_duration.setRange(2, 30)
        sp_duration.setSuffix(" s")
        sp_duration.setValue(int(cfg.get("duration", 5)))
        sp_duration.valueChanged.connect(lambda v: self._save_alert_setting("duration", v))
        form.add_row("Duración en pantalla", sp_duration)

        sld_vol = QSlider(Qt.Horizontal)
        sld_vol.setRange(0, 100)
        sld_vol.setValue(int(cfg.get("volume", 80)))
        lbl_vol_val = ui.label(f"{sld_vol.value()}%", "muted")
        lbl_vol_val.setFixedWidth(38)
        lbl_vol_val.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        sld_vol.valueChanged.connect(lambda v: (lbl_vol_val.setText(f"{v}%"), self._save_alert_setting("volume", v)))
        form.add_row("Volumen del sonido", ui.inline(sld_vol, lbl_vol_val, stretch_end=False))

        cb_sound = QCheckBox("Efectos de sonido habilitados")
        cb_sound.setChecked(bool(cfg.get("sound_enabled", True)))
        cb_sound.toggled.connect(lambda v: self._save_alert_setting("sound_enabled", v))
        form.add_full(cb_sound)

        general.add(form)
        general.add(ui.note("Qué tipos se muestran, sus mínimos, sonidos e imágenes: pestaña Personalización."))
        return general

    def _dash_platforms_panel(self, cfg):
        plats = ui.Panel("Plataformas")
        plat_checks = []
        for pkey, pname in (("twitch", "Twitch"), ("tiktok", "TikTok"), ("kick", "Kick"), ("youtube", "YouTube")):
            cb = QCheckBox(pname)
            cb.setChecked(bool(cfg.get("platforms", {}).get(pkey, True)))
            cb.toggled.connect(lambda v, k=pkey: self._save_plat_toggle(k, v))
            plat_checks.append(cb)
        plats.add(ui.inline(*plat_checks, spacing=18))
        return plats

    def _dash_obs_panel(self):
        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("alerts"))
        obs.add(ui.note("Fuente de navegador en OBS (1920×1080)."))
        return obs

    def _dash_test_panel(self):
        test = ui.Panel("Probar alerta")
        test_form = ui.FormGrid()
        self.cmb_test_type = QComboBox()
        self.cmb_test_type.addItem("Suscripción", "sub")
        self.cmb_test_type.addItem("Resub", "resub")
        self.cmb_test_type.addItem("Follow", "follow")
        self.cmb_test_type.addItem("Regalo", "gift")
        self.cmb_test_type.addItem("Bits", "bits")
        self.cmb_test_type.addItem("Donación (Super Chat)", "donation")
        self.cmb_test_type.addItem("Raid", "raid")
        self.cmb_test_type.addItem("Otro / canje", "other")
        test_form.add_row("Tipo de evento", self.cmb_test_type)

        self.cmb_test_plat = QComboBox()
        self.cmb_test_plat.addItem("Twitch", "twitch")
        self.cmb_test_plat.addItem("TikTok", "tiktok")
        self.cmb_test_plat.addItem("Kick", "kick")
        self.cmb_test_plat.addItem("YouTube", "youtube")
        test_form.add_row("Plataforma", self.cmb_test_plat)

        self.inp_test_user = QLineEdit("ViewerEstrella")
        test_form.add_row("Usuario", self.inp_test_user)

        self.sp_test_amount = QSpinBox()
        self.sp_test_amount.setRange(1, 10000)
        self.sp_test_amount.setValue(5)
        test_form.add_row("Cantidad", self.sp_test_amount)

        self.inp_test_msg = QLineEdit()
        self.inp_test_msg.setPlaceholderText("opcional: lo que escribió el usuario")
        test_form.add_row("Mensaje", self.inp_test_msg)
        test.add(test_form)
        test.add(ui.button_row(ui.button("Enviar alerta de prueba", "primary", on_click=self.trigger_test_alert),
                               align="right"))
        return test

    def _dash_activity_panel(self):
        self.list_alerts_log = ui.log_list()
        self.list_alerts_log.setMinimumHeight(220)
        activity = ui.Panel("Actividad", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_alerts_log.clear),
        ])
        activity.add(self.list_alerts_log, 1)
        return activity

    def trigger_test_alert(self):
        event = sample_event(
            self.cmb_test_type.currentData(), self.cmb_test_plat.currentData(),
            self.inp_test_user.text().strip() or "ViewerEstrella", self.sp_test_amount.value(),
            self.inp_test_msg.text().strip())
        if not self.hub.alerts_ui.send_test(event):
            self.append_alert_log_text(
                f"{time.strftime('%H:%M:%S')}  {ui.MARK_ERROR}  Sin conexión con el servidor local: "
                "la alerta no se envió.")

    def append_alert_log(self, data, is_test=False):
        if not hasattr(self, 'list_alerts_log'):
            return
        tag = "TEST " if is_test else ""
        plat = str(data.get("platform", "")).upper()
        ev_type = str(data.get("type", "")).upper()
        user = data.get("username", "Alguien")
        title = data.get("title", "")
        line = f"{time.strftime('%H:%M:%S')}  {ui.MARK_OK}  {tag}{plat:<7} {ev_type:<6}  {user}: {title}"
        self.append_alert_log_text(line)

    def append_alert_log_text(self, text):
        if not hasattr(self, 'list_alerts_log'):
            return
        ui.append_log(self.list_alerts_log, text, limit=500)

    def create_alerts_viewer(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Así se ve el overlay en OBS. Probá una alerta desde el Panel.", "muted", wrap=True))
        self.alerts_web_view = self.hub.make_preview_view(autoplay=True)
        if sio.connected:
            self.alerts_web_view.setUrl(QUrl(obs_url("alerts")))
        lay.addWidget(self.hub.preview_frame(self.alerts_web_view), 1)
        return body
