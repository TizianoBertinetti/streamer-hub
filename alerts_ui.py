"""Pestaña Personalización de Alertas: cómo se ve la tarjeta y cada tipo de evento.

El overlay vive en backend/public_alerts/ y lee esto de hub_settings.json -> alerts (y en caliente
con "update_alerts_config"). Los sonidos e imágenes propios se copian a
backend/public_alerts/custom/ y se guardan como "custom/<archivo>".
"""

from __future__ import annotations

import os
import re
import shutil

from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QIcon, QPixmap
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QSpinBox,
)

import ui_kit as ui
from ui_theme import theme

CUSTOM_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "backend", "public_alerts", "custom")
MAX_FILE_MB = 15
SOUND_EXT = (".wav", ".mp3", ".ogg")
IMAGE_EXT = (".png", ".jpg", ".jpeg", ".gif", ".webp")

# Tipo -> (nombre, sello y color por defecto). Mismos valores que backend/public_alerts/script.js
TYPES = [
    ("follow", "Follow", "縁", "ai"),
    ("sub", "Suscripción", "祝", "shu"),
    ("resub", "Resub", "継", "beni"),
    ("gift", "Regalo", "贈", "kin"),
    ("bits", "Bits", "銭", "tokiwa"),
    ("donation", "Donación (Super Chat)", "投", "murasaki"),
    ("raid", "Raid", "援", "shu"),
    ("other", "Otros / canjes", "報", "sumi"),
]
TYPE_NAMES = {k: n for k, n, _, _ in TYPES}
# Colores tradicionales del overlay (son datos de la tarjeta de OBS, no de la interfaz)
COLORS = [
    ("shu", "Bermellón · 朱", "#C8402B"),
    ("beni", "Carmín · 紅", "#9E311E"),
    ("ai", "Índigo · 藍", "#2D4C74"),
    ("tokiwa", "Verde pino · 常磐", "#2E6B45"),
    ("kin", "Oro · 金", "#A8741A"),
    ("murasaki", "Violeta · 紫", "#5E4A86"),
    ("sumi", "Tinta · 墨", "#23211D"),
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


class AlertsUI:
    """Arma la pestaña Personalización. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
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

        # Tarjeta (para todas las alertas)
        card = ui.Panel("Tarjeta", "札")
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

        # Por tipo
        per = ui.Panel("Cada tipo de evento", "種類ごと")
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

        # Vista previa en vivo
        preview = ui.Panel("Vista previa", "プレビュー", grow=True)
        self.view = self.hub.make_preview_view(autoplay=True)
        self.view.setMinimumHeight(420)
        self.hub.register_preview(self.view, "alerts")
        preview.add(self.hub.preview_frame(self.view), 1)
        preview.add(ui.note("Es el mismo overlay de OBS, con sonido. «Probar este tipo» manda una alerta "
                            "de ejemplo a OBS y a esta vista."))

        lay.addLayout(ui.columns([card, per], [preview], stretches=[5, 4]))
        self.list_types.setCurrentRow(1)
        return body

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
