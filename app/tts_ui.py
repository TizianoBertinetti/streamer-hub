"""Pestañas del TTS: voces, reglas, cola y registro.

Antes vivía en streamer_hub.pyw.
"""
from PySide6.QtCore import Qt, QObject
from PySide6.QtWidgets import (
    QLineEdit,
    QCheckBox,
    QListWidget,
    QListWidgetItem,
    QSlider,
    QPlainTextEdit,
    QComboBox,
    QSpinBox,
)

from tts import short_voice_name
from ui_theme import theme
import ui_kit as ui


class TtsUI(QObject):
    """Pestañas del TTS: voces, reglas, cola y registro. `hub` es la ventana principal."""

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub

    def create_tts_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.bullets([
            "En el chat: `!tts hola` lee con la voz por defecto (o con tu voz personal).",
            "Cada voz tiene su propio comando (ej.: `!helena hola`), editable en el **Panel**.",
            "Voz personal: `!voz` lista las voces disponibles, `!voz <n|nombre>` fija tu voz preferida "
            "para `!tts` y `!voz reset` la borra.",
            "Moderación por chat (mods y streamer): `!ttsskip` omite el actual, `!ttsclear` vacía la cola, "
            "`!ttspause` / `!ttsresume` pausan o reanudan.",
            "Canjes de Kick: poné el título exacto del canje en **Reglas** y se lee el texto del viewer.",
            "Alertas del stream: activá **Lectura de alertas** para escuchar follows, subs, bits, etc.",
        ])
        doc.heading("Voces")
        doc.paragraph("Usa las voces SAPI instaladas en Windows. Las voces viejas de 32 bits (Loquendo: Jorge, "
                      "Carmen…) también funcionan: instalalas y reiniciá la app.")
        doc.heading("Audio en OBS")
        doc.paragraph("Por defecto suena por la salida predeterminada (OBS la captura como *Audio del escritorio*). "
                      "En **Salida de audio** podés mandarlo a otro dispositivo para tenerlo en su propio canal.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_tts_dash(self):
        cfg = self.hub.settings["tts"]
        body, lay = ui.page_body()

        voices = self._tts_voices_panel(cfg)
        voice_cfg = self._tts_voice_cfg_panel(cfg)
        dictionary = self._tts_dictionary_panel(cfg)
        queue = self._tts_queue_panel(cfg)
        rules_panel = self._tts_rules_panel(cfg)
        alerts_panel = self._tts_alerts_panel(cfg)

        lay.addLayout(ui.columns([voices, self.hub.online_voices_ui.create_panel(),
                                  self.hub.neural_voices_ui.create_panel(), voice_cfg, dictionary],
                                 [queue, rules_panel, alerts_panel]))
        return body

    def _tts_voices_panel(self, cfg):
        # Columna izquierda: voces
        voices = ui.Panel("Voces disponibles")
        self.tts_voice_list = QListWidget()
        self.tts_voice_list.setFixedHeight(150)
        self.tts_voice_list.addItem("Buscando voces instaladas…")
        self.tts_voice_list.itemChanged.connect(self.on_tts_voice_toggled)
        self.tts_voice_list.currentItemChanged.connect(self.on_tts_voice_selected)
        voices.add(self.tts_voice_list)
        voices.add(ui.note("Tildá las voces que se pueden usar desde el chat y elegí una para editarla."))
        return voices

    def _tts_voice_cfg_panel(self, cfg):
        voice_cfg = ui.Panel("Configuración de voz")
        self.lbl_tts_editing = ui.label("Elegí una voz de la lista.", "muted", wrap=True)
        voice_cfg.add(self.lbl_tts_editing)
        form = ui.FormGrid()
        self.inp_tts_voice_cmd = QLineEdit()
        self.inp_tts_voice_cmd.editingFinished.connect(self.on_tts_voice_edited)
        form.add_row("Comando de chat", self.inp_tts_voice_cmd)

        self.sld_tts_volume = QSlider(Qt.Horizontal)
        self.sld_tts_volume.setRange(0, 100)
        self.sld_tts_volume.valueChanged.connect(self.on_tts_voice_edited)
        self.lbl_tts_volume = ui.label("100", "muted")
        self.lbl_tts_volume.setFixedWidth(30)
        self.lbl_tts_volume.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        form.add_row("Volumen", ui.inline(self.sld_tts_volume, self.lbl_tts_volume, stretch_end=False))

        self.sld_tts_rate = QSlider(Qt.Horizontal)
        self.sld_tts_rate.setRange(-10, 10)
        self.sld_tts_rate.valueChanged.connect(self.on_tts_voice_edited)
        self.lbl_tts_rate = ui.label("0", "muted")
        self.lbl_tts_rate.setFixedWidth(30)
        self.lbl_tts_rate.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        form.add_row("Velocidad", ui.inline(self.sld_tts_rate, self.lbl_tts_rate, stretch_end=False))

        self.inp_tts_test = QLineEdit("Hola, esto es una prueba de voz.")
        form.add_row("Texto de prueba", self.inp_tts_test)
        voice_cfg.add(form)
        btn_test = ui.button("Probar voz", "primary", on_click=self.test_tts_voice)
        voice_cfg.add(ui.button_row(btn_test, align="right"))
        self._tts_voice_editor = [self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate, btn_test]
        for w in self._tts_voice_editor:
            w.setEnabled(False)
        return voice_cfg

    def _tts_dictionary_panel(self, cfg):
        dictionary = ui.Panel("Diccionario de pronunciación")
        dictionary.add(ui.label("Un reemplazo por línea, con el formato origen=reemplazo.", "muted", wrap=True))
        rep_lines = "\n".join(f"{k}={v}" for k, v in cfg.get("replacements", {}).items())
        txt_rep = QPlainTextEdit(rep_lines)
        txt_rep.setFont(theme.font("mono", 12))
        txt_rep.setFixedHeight(96)
        txt_rep.setPlaceholderText("xd=jajá\ngg=gé gé")
        def on_rep_changed():
            reps = {}
            for line in txt_rep.toPlainText().splitlines():
                line = line.strip()
                if "=" in line:
                    k, v = line.split("=", 1)
                    if k.strip():
                        reps[k.strip()] = v.strip()
            self._set_tts("replacements", reps)
        txt_rep.textChanged.connect(on_rep_changed)
        dictionary.add(txt_rep)

        # Columna derecha: cola + reglas
        return dictionary

    def _tts_queue_panel(self, cfg):
        queue = ui.Panel("Cola de mensajes")
        self.tts_now = ui.NowPlaying("En silencio", "Leyendo", "Nada en lectura")
        queue.add(self.tts_now)
        self.tts_queue_list = QListWidget()
        self.tts_queue_list.setFixedHeight(150)
        queue.add(self.tts_queue_list)
        self.btn_tts_pause = ui.button("Pausar", checkable=True)
        self.btn_tts_pause.toggled.connect(self.on_tts_pause_toggled)
        queue.add(ui.button_row(
            ui.button("Omitir actual", on_click=self.hub.tts_engine.skip),
            ui.button("Quitar", on_click=lambda: self.hub.tts_engine.remove(self.tts_queue_list.currentRow())),
            ui.button("Vaciar", "danger", on_click=self.hub.tts_engine.clear),
            self.btn_tts_pause,
        ))

        return queue

    def _tts_rules_panel(self, cfg):
        def bind_check(text, key):
            cb = QCheckBox(text)
            cb.setChecked(cfg[key])
            cb.toggled.connect(lambda v: self._set_tts(key, v))
            return cb

        def bind_spin(key, minimum, maximum, suffix=""):
            sp = QSpinBox()
            sp.setRange(minimum, maximum)
            sp.setSuffix(suffix)
            sp.setValue(int(cfg[key]))
            sp.valueChanged.connect(lambda v: self._set_tts(key, v))
            return sp

        def bind_line(key):
            inp = QLineEdit(cfg[key])
            inp.editingFinished.connect(lambda: self._set_tts(key, inp.text().strip()))
            return inp

        rules_panel = ui.Panel("Reglas")
        rules = ui.FormGrid()
        self.cb_tts_enabled = bind_check("TTS activado", "enabled")
        self.cb_tts_enabled.toggled.connect(lambda _: self.hub.update_deck_grid_states())
        rules.add_full(ui.inline(self.cb_tts_enabled, bind_check("Leer el nombre de usuario", "read_username"),
                                 spacing=24))
        rules.add_spacing(2)
        rules.add_row("Comando general", bind_line("default_command"))

        self.cmb_tts_default_voice = QComboBox()
        self.cmb_tts_default_voice.currentIndexChanged.connect(
            lambda _: self._set_tts("default_voice", self.cmb_tts_default_voice.currentData() or ""))
        rules.add_row("Voz por defecto", self.cmb_tts_default_voice)

        self.cmb_tts_output = QComboBox()
        self.cmb_tts_output.addItem("Predeterminada de Windows", "")
        self.cmb_tts_output.currentIndexChanged.connect(
            lambda _: self._set_tts("output", self.cmb_tts_output.currentData() or ""))
        rules.add_row("Salida de audio", self.cmb_tts_output)

        cmb_perm = QComboBox()
        cmb_perm.addItem("Todos", "all")
        cmb_perm.addItem("Solo subs, VIPs y mods", "subs")
        cmb_perm.addItem("Solo mods", "mods")
        perm_curr = cfg.get("permission", "all")
        if perm_curr in ("mods", "solo mods"):
            idx_perm = 2
        elif perm_curr in ("subs", "subs_vips_mods", "solo subs+vips+mods", "sub_vip_mod"):
            idx_perm = 1
        else:
            idx_perm = 0
        cmb_perm.setCurrentIndex(idx_perm)
        cmb_perm.currentIndexChanged.connect(lambda _: self._set_tts("permission", cmb_perm.currentData()))
        rules.add_row("Quién puede usarlo", cmb_perm)

        rules.add_row("Largo máximo", bind_spin("max_length", 0, 1000, " caracteres"))
        rules.add_row("Cooldown por usuario", bind_spin("cooldown", 0, 3600, " s"))
        rules.add_row("Máximo en cola", bind_spin("max_queue", 1, 200, " mensajes"))
        rules.add_row("Máx. por usuario", bind_spin("max_per_user", 1, 50, " mensajes"))

        plat_checks = []
        for key, name in (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")):
            cb = QCheckBox(name)
            cb.setChecked(cfg["platforms"].get(key, True))
            cb.toggled.connect(lambda v, k=key: (cfg["platforms"].__setitem__(k, v), self.hub.schedule_settings_save()))
            plat_checks.append(cb)
        rules.add_row("Plataformas", ui.inline(*plat_checks, spacing=14))

        inp_reward = bind_line("kick_reward")
        inp_reward.setPlaceholderText("Título exacto del canje (vacío = desactivado)")
        rules.add_row("Canje de Kick", inp_reward)

        inp_banned = QLineEdit(", ".join(cfg["banned_words"]))
        inp_banned.setPlaceholderText("separadas por coma")
        inp_banned.editingFinished.connect(lambda: self._set_tts(
            "banned_words", [w.strip() for w in inp_banned.text().split(",") if w.strip()]))
        rules.add_row("Palabras prohibidas", inp_banned)

        inp_blocked = QLineEdit(", ".join(cfg.get("blocked_users", [])))
        inp_blocked.setPlaceholderText("separados por coma")
        inp_blocked.editingFinished.connect(lambda: self._set_tts(
            "blocked_users", [u.strip() for u in inp_blocked.text().split(",") if u.strip()]))
        rules.add_row("Usuarios bloqueados", inp_blocked)

        inp_mod_prefix = QLineEdit(cfg.get("mod_prefix", "!tts"))
        inp_mod_prefix.setPlaceholderText("ej.: !tts")
        inp_mod_prefix.editingFinished.connect(lambda: self._set_tts("mod_prefix", inp_mod_prefix.text().strip() or "!tts"))
        rules.add_row("Prefijo de comandos mods", inp_mod_prefix)

        # Los nombres de dispositivos de audio son larguísimos: que no estiren la columna
        for combo in (self.cmb_tts_default_voice, self.cmb_tts_output, cmb_perm):
            combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            combo.setMinimumContentsLength(12)
        rules_panel.add(rules)
        return rules_panel

    def _tts_alerts_panel(self, cfg):
        alerts_panel = ui.Panel("Lectura de alertas")
        cb_alerts = QCheckBox("Leer las alertas del stream en voz alta")
        cb_alerts.setChecked(cfg.get("read_alerts", False))
        cb_alerts.toggled.connect(lambda v: (self._set_tts("read_alerts", v), self.hub.update_deck_grid_states()))
        self.cb_tts_read_alerts = cb_alerts
        alerts_panel.add(cb_alerts)
        alerts_panel.add(ui.DocText("Plantillas por tipo de evento. Variables: `{user}`, `{amount}`, `{platform}`.",
                                    role="muted"))

        tmpl = ui.FormGrid()

        def add_tmpl_field(event_key, label_str):
            val = cfg.get("alert_templates", {}).get(event_key, "")
            inp = QLineEdit(val)
            def _save_tmpl():
                if "alert_templates" not in cfg:
                    cfg["alert_templates"] = {}
                cfg["alert_templates"][event_key] = inp.text().strip()
                self.hub.schedule_settings_save()
            inp.editingFinished.connect(_save_tmpl)
            tmpl.add_row(label_str, inp)

        add_tmpl_field("follow", "Follow")
        add_tmpl_field("sub", "Sub")
        add_tmpl_field("resub", "Resub")
        add_tmpl_field("gift", "Regalo")
        add_tmpl_field("bits", "Bits")
        add_tmpl_field("donation", "Donación")
        add_tmpl_field("raid", "Raid")
        add_tmpl_field("other", "Otros")
        alerts_panel.add(tmpl)
        return alerts_panel

    def create_tts_viewer(self):
        body, lay = ui.page_body(scroll=False)
        self.tts_log_list = ui.log_list()
        panel = ui.Panel("Registro en vivo", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.tts_log_list.clear),
        ])
        panel.add(self.tts_log_list, 1)
        lay.addWidget(panel, 1)
        return body

    def _set_tts(self, key, value):
        self.hub.settings["tts"][key] = value
        self.hub.schedule_settings_save()

    def on_tts_voices_changed(self, voices):
        cfg = self.hub.settings["tts"]
        self.tts_voice_list.blockSignals(True)
        self.tts_voice_list.clear()
        for v in voices:
            label = short_voice_name(v["name"]) + ("  (32 bits)" if v["arch"] == "32" else "")
            item = QListWidgetItem(f"{label} — {cfg['voices'][v['name']]['command']}")
            item.setToolTip(v["name"])
            item.setData(Qt.UserRole, v["name"])
            item.setFlags(item.flags() | Qt.ItemIsUserCheckable)
            item.setCheckState(Qt.Checked if cfg["voices"][v["name"]]["enabled"] else Qt.Unchecked)
            self.tts_voice_list.addItem(item)
        self.tts_voice_list.blockSignals(False)
        if not voices:
            self.tts_voice_list.addItem("No se encontraron voces instaladas")

        self.cmb_tts_default_voice.blockSignals(True)
        self.cmb_tts_default_voice.clear()
        for v in voices:
            self.cmb_tts_default_voice.addItem(short_voice_name(v["name"]), v["name"])
        self.cmb_tts_default_voice.setCurrentIndex(max(0, self.cmb_tts_default_voice.findData(cfg["default_voice"])))
        self.cmb_tts_default_voice.blockSignals(False)
        self.hub.schedule_settings_save()  # guarda los comandos por defecto de voces nuevas

    def on_tts_outputs_changed(self, outputs):
        self.cmb_tts_output.blockSignals(True)
        while self.cmb_tts_output.count() > 1:
            self.cmb_tts_output.removeItem(1)
        for name in outputs:
            self.cmb_tts_output.addItem(name, name)
        self.cmb_tts_output.setCurrentIndex(max(0, self.cmb_tts_output.findData(self.hub.settings["tts"]["output"])))
        self.cmb_tts_output.blockSignals(False)

    def on_tts_voice_toggled(self, item):
        name = item.data(Qt.UserRole)
        if name:
            self.hub.settings["tts"]["voices"][name]["enabled"] = item.checkState() == Qt.Checked
            self.hub.schedule_settings_save()

    def on_tts_voice_selected(self, item, _previous=None):
        name = item.data(Qt.UserRole) if item else None
        self._tts_editing = name
        for w in self._tts_voice_editor:
            w.setEnabled(bool(name))
        if not name:
            return
        vcfg = self.hub.settings["tts"]["voices"][name]
        self.lbl_tts_editing.setText(f"Editando: <b>{name}</b>")
        for w in (self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate):
            w.blockSignals(True)
        self.inp_tts_voice_cmd.setText(vcfg["command"])
        self.sld_tts_volume.setValue(vcfg["volume"])
        self.sld_tts_rate.setValue(vcfg["rate"])
        for w in (self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate):
            w.blockSignals(False)
        self.lbl_tts_volume.setText(str(vcfg['volume']))
        self.lbl_tts_rate.setText(str(vcfg['rate']))

    def on_tts_voice_edited(self, *_):
        name = getattr(self, '_tts_editing', None)
        if not name:
            return
        vcfg = self.hub.settings["tts"]["voices"][name]
        cmd = self.inp_tts_voice_cmd.text().strip().lower()
        if cmd and not cmd.startswith("!"):
            cmd = "!" + cmd
        vcfg["command"] = cmd
        vcfg["volume"] = self.sld_tts_volume.value()
        vcfg["rate"] = self.sld_tts_rate.value()
        self.lbl_tts_volume.setText(str(vcfg['volume']))
        self.lbl_tts_rate.setText(str(vcfg['rate']))
        item = self.tts_voice_list.currentItem()
        if item:
            self.tts_voice_list.blockSignals(True)
            item.setText(f"{short_voice_name(name)} — {cmd}")
            self.tts_voice_list.blockSignals(False)
        self.hub.schedule_settings_save()

    def test_tts_voice(self):
        name = getattr(self, '_tts_editing', None)
        text = self.inp_tts_test.text().strip()
        if name and text:
            self.hub.tts_engine.speak_test(name, text)

    def on_tts_pause_toggled(self, paused):
        self.btn_tts_pause.setText("Reanudar" if paused else "Pausar")
        self.hub.tts_engine.set_paused(paused)

    def on_tts_queue_changed(self, items):
        self.tts_queue_list.clear()
        for idx, text in enumerate(items):
            self.tts_queue_list.addItem(f"{idx + 1}. {text}")

    def on_tts_now_playing(self, text):
        self.tts_now.set_text(text)

    def append_tts_log(self, line):
        ui.append_log(self.tts_log_list, line, limit=500)
