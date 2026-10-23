"""VideoShare → Canciones: los viewers piden canciones por chat y suenan sin mostrar el video.

La cola es otro VideoShareManager (videoshare.py, canal "music") con los ajustes de "songs".
Acá solo la interfaz (ui_kit, ver CLAUDE.md).
"""
from PySide6.QtCore import Qt, QObject
from PySide6.QtWidgets import QCheckBox, QComboBox, QLineEdit, QListWidget, QSlider, QSpinBox

import ui_kit as ui


class SongsUI(QObject):
    """`hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub

    # --- Campos que guardan en settings["songs"] ---
    def _save(self, key, value):
        self.hub.settings["songs"][key] = value
        self.hub.schedule_settings_save()

    def _spin(self, key, lo, hi, suffix, special=None):
        spin = QSpinBox()
        spin.setRange(lo, hi)
        spin.setSuffix(suffix)
        if special:
            spin.setSpecialValueText(special)
        spin.setValue(int(self.hub.settings["songs"].get(key, lo)))
        spin.valueChanged.connect(lambda v: self._save(key, v))
        return spin

    def _check(self, text, key):
        cb = QCheckBox(text)
        cb.setChecked(bool(self.hub.settings["songs"].get(key, False)))
        cb.toggled.connect(lambda v: self._save(key, v))
        return cb

    def _text(self, key, fallback="", placeholder=""):
        inp = QLineEdit(str(self.hub.settings["songs"].get(key, fallback)))
        inp.setPlaceholderText(placeholder)
        inp.editingFinished.connect(lambda: self._save(key, inp.text().strip() or fallback))
        return inp

    def _list(self, key):
        inp = QLineEdit(", ".join(self.hub.settings["songs"].get(key, [])))
        inp.setPlaceholderText("separados por coma")
        inp.editingFinished.connect(lambda: self._save(key, [w.strip() for w in inp.text().split(",") if w.strip()]))
        return inp

    # --- Pestaña ---
    def create_page(self):
        cfg = self.hub.settings["songs"]
        songs = self.hub.songs
        body, lay = ui.page_body()

        queue = self._songs_queue_panel(cfg, songs)
        add = self._songs_add_panel(songs)
        log = self._songs_log_panel()
        req = self._songs_requests_panel(cfg)
        screen = self._songs_screen_panel(cfg)
        mix = self._songs_mix_panel()

        lay.addLayout(ui.columns([queue, add, log], [req, screen, mix], stretches=[3, 2]))
        return body

    def _songs_queue_panel(self, cfg, songs):
        queue = ui.Panel("Canciones pedidas")
        queue.add(self._check("Aceptar pedidos de canciones por chat", "enabled"))
        self.now = ui.NowPlaying("En silencio", "Suena", "Ninguna canción")
        queue.add(self.now)
        self.btn_pause = ui.button("Pausar", on_click=songs.toggle_pause)
        self.btn_pause.setEnabled(False)
        queue.add(ui.button_row(
            ui.button("Siguiente", "primary", on_click=songs.play_next),
            self.btn_pause,
            ui.button("Detener", on_click=songs.stop),
        ))
        sl_vol = QSlider(Qt.Horizontal)
        sl_vol.setRange(0, 100)
        sl_vol.setValue(int(cfg.get("volume", 50)))
        lbl_vol = ui.label(f"{sl_vol.value()}%", "muted")
        lbl_vol.setMinimumWidth(40)
        sl_vol.valueChanged.connect(lambda v: lbl_vol.setText(f"{v}%"))
        sl_vol.sliderReleased.connect(lambda: (songs.set_volume(sl_vol.value()), self.hub.schedule_settings_save()))
        vol = ui.FormGrid()
        vol.add_row("Volumen", ui.inline(sl_vol, lbl_vol, stretch_end=False))
        queue.add(vol)
        self.list_queue = QListWidget()
        self.list_queue.setMinimumHeight(150)
        queue.add(self.list_queue)
        queue.add(ui.button_row(
            ui.button("Quitar", "danger", "small", on_click=lambda: songs.remove(self.list_queue.currentRow())),
            ui.button("Vaciar cola", "danger", "small", on_click=songs.clear),
        ))
        queue.add(ui.note("Suenan en la misma fuente de navegador de VideoShare, sin mostrar el video. Si el chat "
                          "pide un video, la canción se pausa y después sigue."))
        return queue

    def _songs_add_panel(self, songs):
        add = ui.Panel("Agregar una canción")
        inp = QLineEdit()
        inp.setPlaceholderText("Nombre de la canción o link de YouTube")

        def add_manual():
            text = inp.text().strip()
            if text and songs.add_request(text, "streamer", privileged=True):
                inp.clear()

        inp.returnPressed.connect(add_manual)
        add.add(ui.inline(inp, ui.button("Agregar", on_click=add_manual), stretch_end=False))
        return add

    def _songs_requests_panel(self, cfg):
        req = ui.Panel("Pedidos")
        form = ui.FormGrid()
        form.add_row("Comando", self._text("command", "!sr"))
        form.add_full(self._check("Se puede pedir por el nombre, sin link", "search"))
        perm = QComboBox()
        for text, value in (("Todos", "all"), ("Solo subs, VIPs y mods", "subs"), ("Solo mods", "mods")):
            perm.addItem(text, value)
        perm.setCurrentIndex(max(0, perm.findData(cfg.get("permission", "all"))))
        perm.currentIndexChanged.connect(lambda _: self._save("permission", perm.currentData()))
        form.add_row("Quién puede pedir", perm)
        form.add_row("Por usuario", self._spin("max_per_user", 1, 20, " en cola"))
        form.add_row("Cola máxima", self._spin("max_queue", 1, 200, " canciones"))
        form.add_row("Cooldown por usuario", self._spin("user_cooldown", 0, 3600, " s", "Sin cooldown"))
        form.add_row("Duración máxima", self._spin("max_length", 0, 180, " min", "Sin límite"))
        form.add_full(self._check("Aceptar solo música", "only_music"))
        form.add_full(ui.note("«Solo música» rechaza lo que YouTube no tenga en su categoría Música."))
        form.add_spacing(2)
        form.add_row("Comando para saltar", self._text("skip_command", "", "vacío = desactivado"))
        form.add_row("Votos para saltar", self._spin("skip_votes", 0, 100, " votos", "Solo mods"))
        form.add_row("Usuarios bloqueados", self._list("blocked_users"))
        form.add_row("Palabras bloqueadas", self._list("blocked_words"))
        req.add(form)
        return req

    def _songs_screen_panel(self, cfg):
        screen = ui.Panel("Rótulo en pantalla")
        seg = ui.Segmented([("always", "Siempre"), ("start", "Al empezar"), ("never", "Nunca")],
                           cfg.get("tag_mode", "start"))
        spin_tag = self._spin("tag_seconds", 2, 120, " s")
        spin_tag.setEnabled(cfg.get("tag_mode", "start") == "start")

        def set_tag(mode):
            self._save("tag_mode", mode)
            spin_tag.setEnabled(mode == "start")

        seg.changed.connect(set_tag)
        form = ui.FormGrid()
        form.add_row("Mostrar", seg)
        form.add_row("Durante", spin_tag)
        screen.add(form)
        return screen

    def _songs_mix_panel(self):
        mix = ui.Panel("Con videos de VideoShare")
        form = ui.FormGrid()
        form.add_full(self._check("La música sigue sonando mientras hay un video", "overlap"))
        form.add_row("Volumen de la música con video", self._spin("duck", 0, 100, " %"))
        form.add_full(ui.note("Con la casilla apagada, la música se pausa mientras dura el video. "
                              "El cambio se aplica al empezar el próximo pedido."))
        mix.add(form)
        return mix

    def _songs_log_panel(self):
        self.list_log = ui.log_list(130)
        log = ui.Panel("Actividad", actions=[ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear)])
        log.add(self.list_log)
        return log

    # --- Señales del gestor ---
    def on_queue_changed(self, items):
        if not hasattr(self, "list_queue"):
            return
        row = self.list_queue.currentRow()
        self.list_queue.clear()
        for idx, text in enumerate(items):
            self.list_queue.addItem(f"{idx + 1}. {text}")
        if 0 <= row < len(items):
            self.list_queue.setCurrentRow(row)

    def on_now_playing(self, text):
        if hasattr(self, "now"):
            self.now.set_text(text)
            self.btn_pause.setEnabled(bool(text))

    def on_paused(self, paused):
        if hasattr(self, "btn_pause"):
            self.btn_pause.setText("Reanudar" if paused else "Pausar")

    def append_log(self, line):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line, limit=300)
