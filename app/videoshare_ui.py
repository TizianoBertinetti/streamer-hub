"""Pestañas de VideoShare: panel con la cola, configuración, reproductor e información.

Antes vivía en streamer_hub.pyw.
"""
from PySide6.QtCore import Qt, QObject
from PySide6.QtWidgets import QLineEdit, QGridLayout, QCheckBox, QListWidget, QSlider, QComboBox, QSpinBox

import ui_kit as ui


class VideoShareUI(QObject):
    """Pestañas de VideoShare: panel con la cola, configuración, reproductor e información. `hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub

    def create_videoshare_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.steps([
            "En el chat: `!play <link>` (YouTube, Shorts, YouTube Music, TikTok y links cortos vm.tiktok.com).",
            "En OBS: agregá una *Fuente de navegador* con el link del **Panel** y tildá "
            "*Controlar audio a través de OBS*.",
            "Con *Reproducción automática*, cuando termina un video arranca el siguiente de la cola.",
            "La pestaña **Reproductor** es una vista previa sin sonido de lo que se ve en OBS.",
        ])
        doc.heading("Duración por tipo")
        doc.paragraph("Antes de entrar a la cola, la app busca el título y la duración de cada video. "
                      "Así sabe si es un **corto** (Shorts y TikTok), **música** (videos de la categoría "
                      "Música de YouTube) o un **video** común, y cada tipo se reproduce entero o "
                      "recortado a los segundos que elijas en **Configuración**.")
        doc.bullets([
            "Si el link trae un minuto de inicio (`?t=1m30s`), el video arranca ahí y el recorte se cuenta desde ese punto.",
            "Los videos que se reproducen enteros y superan la *duración máxima* se rechazan.",
            "Los directos y los videos que el autor no deja reproducir fuera de YouTube se rechazan.",
        ])
        doc.note("Si YouTube o TikTok no responden, el video entra igual como *video* común.")
        doc.heading("Saltar y moderación")
        doc.bullets([
            "`!skip`: los mods y el streamer saltan el video al instante; el que lo pidió puede saltar el suyo.",
            "El resto del chat vota: al llegar a los votos configurados, se pasa al siguiente.",
            "Los mods y el streamer no tienen límite de pedidos ni cooldown.",
        ])
        doc.heading("Canciones")
        doc.paragraph("En la pestaña **Canciones** se activan los pedidos de música: `!sr <nombre o link>` busca "
                      "la canción en YouTube y la pone en una cola aparte. Suena por la misma fuente de "
                      "navegador, sin mostrar el video, con un rótulo de quién la pidió.")
        doc.bullets([
            "Si alguien pide un video con `!play`, la canción se pausa y sigue cuando el video termina.",
            "`!next` salta la canción, con las mismas reglas que `!skip`.",
            "La música con derechos de autor puede silenciar el VOD o los clips del stream.",
        ])
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def _vs_save(self, key, value):
        self.hub.settings["videoshare"][key] = value
        self.hub.schedule_settings_save()

    def _vs_spin(self, key, lo, hi, suffix, special=None):
        spin = QSpinBox()
        spin.setRange(lo, hi)
        spin.setSuffix(suffix)
        if special:
            spin.setSpecialValueText(special)
        spin.setValue(int(self.hub.settings["videoshare"].get(key, lo)))
        spin.valueChanged.connect(lambda v: self._vs_save(key, v))
        return spin

    def _vs_check(self, text, key, default=True):
        cb = QCheckBox(text)
        cb.setChecked(bool(self.hub.settings["videoshare"].get(key, default)))
        cb.toggled.connect(lambda v: self._vs_save(key, v))
        return cb

    def _vs_list_field(self, key, placeholder="separados por coma"):
        inp = QLineEdit(", ".join(self.hub.settings["videoshare"].get(key, [])))
        inp.setPlaceholderText(placeholder)
        inp.editingFinished.connect(lambda: self._vs_save(
            key, [w.strip() for w in inp.text().split(",") if w.strip()]))
        return inp

    def create_videoshare_config(self):
        cfg = self.hub.settings["videoshare"]
        body, lay = ui.page_body()
        req = self._vs_requests_panel(cfg)
        mod = self._vs_moderation_panel(cfg)
        dur = self._vs_duration_panel(cfg)
        screen = self._vs_screen_panel(cfg)

        lay.addLayout(ui.columns([req, mod], [dur, screen], stretches=[1, 1]))
        return body

    def _vs_requests_panel(self, cfg):
        req = ui.Panel("Pedidos")
        form = ui.FormGrid()
        self.cb_vs_enabled = QCheckBox("Aceptar pedidos de videos por chat")
        self.cb_vs_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_vs_enabled.toggled.connect(lambda v: (
            self._vs_save("enabled", v),
            self.hub.deck_controller._notify_toggle_changed("videoshare.enabled", v),
            self.hub.update_deck_grid_states()
        ))
        form.add_full(self.cb_vs_enabled)
        form.add_spacing(2)

        inp_cmd = QLineEdit(cfg["command"])
        inp_cmd.editingFinished.connect(lambda: self._vs_save("command", inp_cmd.text().strip() or "!play"))
        form.add_row("Comando", inp_cmd)

        cmb_perm = QComboBox()
        for text, value in (("Todos", "all"), ("Solo subs, VIPs y mods", "subs"), ("Solo mods", "mods")):
            cmb_perm.addItem(text, value)
        cmb_perm.setCurrentIndex(max(0, cmb_perm.findData(cfg.get("permission", "all"))))
        cmb_perm.currentIndexChanged.connect(lambda _: self._vs_save("permission", cmb_perm.currentData()))
        form.add_row("Quién puede pedir", cmb_perm)

        plats = [self._vs_check(name, key) for key, name in (("youtube", "YouTube"), ("tiktok", "TikTok"))]
        form.add_row("Plataformas", ui.inline(*plats, spacing=18))
        form.add_row("Por usuario", self._vs_spin("max_per_user", 1, 20, " en cola"))
        form.add_row("Cola máxima", self._vs_spin("max_queue", 1, 200, " videos"))
        form.add_row("Cooldown por usuario", self._vs_spin("user_cooldown", 0, 3600, " s", "Sin cooldown"))
        form.add_spacing(2)
        form.add_full(self._vs_check("Reproducción automática", "autoplay"))
        form.add_row("Pausa entre videos", self._vs_spin("gap", 0, 60, " s", "Sin pausa"))
        req.add(form)
        return req

    def _vs_duration_panel(self, cfg):
        dur = ui.Panel("Duración")
        grid = QGridLayout()
        grid.setHorizontalSpacing(12)
        grid.setVerticalSpacing(8)
        for col, text in enumerate(("Tipo", "Aceptar", "Se reproduce", "Recortar a")):
            grid.addWidget(ui.field_label(text), 0, col)
        limits = cfg.setdefault("limits", {})
        allowed = cfg.setdefault("allowed_kinds", {})
        rows = (("short", "Cortos", "Shorts y TikTok"),
                ("music", "Música", "Videos de la categoría Música de YouTube"),
                ("video", "Videos", "Todo lo demás"))
        for row, (kind, name, hint) in enumerate(rows, start=1):
            rule = limits.setdefault(kind, {"mode": "full", "seconds": 60})
            name_lbl = ui.label(name)
            name_lbl.setToolTip(hint)
            grid.addWidget(name_lbl, row, 0)

            cb = QCheckBox()
            cb.setChecked(bool(allowed.get(kind, True)))
            cb.setToolTip(f"Aceptar pedidos de {name.lower()}")
            grid.addWidget(cb, row, 1)

            seg = ui.Segmented([("full", "Entero"), ("limit", "Recortado")], rule.get("mode", "full"))
            grid.addWidget(seg, row, 2)

            spin = QSpinBox()
            spin.setRange(5, 3600)
            spin.setSuffix(" s")
            spin.setValue(int(rule.get("seconds", 60)))
            grid.addWidget(spin, row, 3)

            def refresh(k=kind, sg=seg, sp=spin):
                on = bool(allowed.get(k, True))
                sg.setEnabled(on)
                sp.setEnabled(on and limits[k].get("mode") == "limit")

            def set_allowed(v, k=kind, r=refresh):
                allowed[k] = v
                r()
                self.hub.schedule_settings_save()

            def set_mode(mode, k=kind, r=refresh):
                limits[k]["mode"] = mode
                r()
                self.hub.schedule_settings_save()

            def set_seconds(v, k=kind):
                limits[k]["seconds"] = v
                self.hub.schedule_settings_save()

            cb.toggled.connect(set_allowed)
            seg.changed.connect(set_mode)
            spin.valueChanged.connect(set_seconds)
            refresh()
        grid.setColumnStretch(2, 1)
        dur.add(grid)
        dur.add(ui.hrule())
        form = ui.FormGrid()
        form.add_row("Duración máxima", self._vs_spin("max_length", 0, 600, " min", "Sin límite"))
        form.add_full(ui.note("Para los tipos que se reproducen enteros: lo que dure más se rechaza."))
        form.add_spacing(2)
        form.add_full(self._vs_check("Respetar el minuto de inicio del link (?t=)", "respect_start"))
        form.add_full(self._vs_check("Aceptar directos (no terminan solos)", "allow_live", False))
        form.add_full(self._vs_check("Bajar el volumen al final de los videos recortados", "fade_out"))
        dur.add(form)
        return dur

    def _vs_moderation_panel(self, cfg):
        mod = ui.Panel("Saltar y moderación")
        form = ui.FormGrid()
        inp_skip = QLineEdit(cfg.get("skip_command", "!skip"))
        inp_skip.setPlaceholderText("vacío = desactivado")
        inp_skip.editingFinished.connect(lambda: self._vs_save("skip_command", inp_skip.text().strip()))
        form.add_row("Comando para saltar", inp_skip)
        form.add_row("Votos para saltar", self._vs_spin("skip_votes", 0, 100, " votos", "Solo mods"))
        form.add_full(self._vs_check("El que pidió el video puede saltarlo", "requester_can_skip"))
        form.add_spacing(2)
        form.add_row("Usuarios bloqueados", self._vs_list_field("blocked_users"))
        form.add_row("Palabras bloqueadas", self._vs_list_field("blocked_words"))
        form.add_full(ui.note("Las palabras bloqueadas se buscan en el título y el canal del video."))
        mod.add(form)
        return mod

    def _vs_screen_panel(self, cfg):
        screen = ui.Panel("En pantalla")
        form = ui.FormGrid()
        seg_tag = ui.Segmented([("always", "Siempre"), ("start", "Al empezar"), ("never", "Nunca")],
                               cfg.get("tag_mode", "always"))
        spin_tag = self._vs_spin("tag_seconds", 2, 120, " s")
        spin_tag.setEnabled(cfg.get("tag_mode") == "start")

        def set_tag(mode):
            self._vs_save("tag_mode", mode)
            spin_tag.setEnabled(mode == "start")

        seg_tag.changed.connect(set_tag)
        seg_fit = ui.Segmented([("center", "Al centro"), ("left", "Izquierda"), ("right", "Derecha"),
                                ("full", "Con relleno")], cfg.get("vertical_fit", "center"))
        seg_fit.changed.connect(lambda mode: self._vs_save("vertical_fit", mode))
        form.add_row("TikTok y Shorts", seg_fit,
                     hint="Sale solo el video, con su forma, y se ve el stream a los costados. "
                          "«Con relleno» ocupa toda la pantalla y rellena los costados.")
        form.add_row("Rótulo «pedido por»", seg_tag)
        form.add_row("Mostrar durante", spin_tag)
        form.add_full(self._vs_check("Mostrar el título del video en el rótulo", "show_title"))
        screen.add(form)
        screen.add(ui.note("El volumen y la pausa están en el Panel."))
        return screen

    def create_videoshare_dash(self):
        cfg = self.hub.settings["videoshare"]
        body, lay = ui.page_body()

        # Reproducción
        queue = ui.Panel("Cola de reproducción")
        self.vs_now = ui.NowPlaying("Detenido", "Reproduciendo", "Nada en reproducción")
        queue.add(self.vs_now)
        self.btn_vs_pause = ui.button("Pausar", on_click=self.hub.videoshare.toggle_pause)
        self.btn_vs_pause.setEnabled(False)
        queue.add(ui.button_row(
            ui.button("Siguiente", "primary", on_click=self.hub.videoshare.play_next),
            self.btn_vs_pause,
            ui.button("Detener", on_click=self.hub.videoshare.stop),
        ))

        sl_vol = QSlider(Qt.Horizontal)
        sl_vol.setRange(0, 100)
        sl_vol.setValue(int(cfg.get("volume", 100)))
        lbl_vol = ui.label(f"{sl_vol.value()}%", "muted")
        lbl_vol.setMinimumWidth(40)
        sl_vol.valueChanged.connect(lambda v: lbl_vol.setText(f"{v}%"))
        sl_vol.sliderReleased.connect(lambda: (self.hub.videoshare.set_volume(sl_vol.value()),
                                               self.hub.schedule_settings_save()))
        vol_form = ui.FormGrid()
        vol_form.add_row("Volumen", ui.inline(sl_vol, lbl_vol, stretch_end=False))
        queue.add(vol_form)
        queue.add(ui.note("Solo YouTube; el volumen de TikTok se maneja desde OBS."))

        self.list_vs_queue = QListWidget()
        self.list_vs_queue.setMinimumHeight(180)
        queue.add(self.list_vs_queue)

        def move(delta):
            row = self.hub.videoshare.move(self.list_vs_queue.currentRow(), delta)
            self.list_vs_queue.setCurrentRow(row)

        queue.add(ui.button_row(
            ui.button("Subir", "ghost", "small", on_click=lambda: move(-1)),
            ui.button("Bajar", "ghost", "small", on_click=lambda: move(1)),
            ui.button("Quitar", "danger", "small",
                      on_click=lambda: self.hub.videoshare.remove(self.list_vs_queue.currentRow())),
            ui.button("Vaciar cola", "danger", "small", on_click=self.hub.videoshare.clear),
        ))

        # Agregar un video a mano (sin límites, como un mod)
        add = ui.Panel("Agregar un video")
        inp_url = QLineEdit()
        inp_url.setPlaceholderText("Link de YouTube o TikTok")

        def add_manual():
            url = inp_url.text().strip()
            if url and self.hub.videoshare.add_url(url, "streamer", privileged=True):
                inp_url.clear()

        inp_url.returnPressed.connect(add_manual)
        add.add(ui.inline(inp_url, ui.button("Agregar", on_click=add_manual), stretch_end=False))
        add.add(ui.note("Pasa los mismos filtros de duración, sin límite de cola."))

        # Link para OBS
        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("videoshare"))
        obs.add(ui.note("Fuente de navegador en OBS (sugerido 1280×720)."))

        self.list_vs_log = ui.log_list(150)
        log = ui.Panel("Actividad", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_vs_log.clear),
        ])
        log.add(self.list_vs_log)

        lay.addLayout(ui.columns([queue, add], [obs, log], stretches=[3, 2]))
        return body

    def create_videoshare_viewer(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Vista previa sin sonido de lo que se ve en OBS.", "muted"))
        self.vs_web_view = self.hub.make_preview_view(autoplay=True)
        lay.addWidget(self.hub.preview_frame(self.vs_web_view), 1)
        return body

    def on_vs_queue_changed(self, items):
        row = self.list_vs_queue.currentRow()
        self.list_vs_queue.clear()
        for idx, text in enumerate(items):
            self.list_vs_queue.addItem(f"{idx + 1}. {text}")
        if 0 <= row < len(items):
            self.list_vs_queue.setCurrentRow(row)

    def on_vs_now_playing(self, text):
        self.vs_now.set_text(text)
        if hasattr(self, "btn_vs_pause"):
            self.btn_vs_pause.setEnabled(bool(text))

    def on_vs_paused(self, paused):
        self.btn_vs_pause.setText("Reanudar" if paused else "Pausar")

    def append_vs_log(self, line):
        ui.append_log(self.list_vs_log, line, limit=300)
