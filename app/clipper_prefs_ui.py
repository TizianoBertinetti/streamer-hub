"""Clipper → Preferencias y la ayuda."""
from __future__ import annotations

import os
import shutil

from PySide6.QtWidgets import (
    QCheckBox, QComboBox, QFileDialog, QLineEdit, QPlainTextEdit, QSpinBox,
)

import clip_render as render
import ui_kit as ui
from clipper import SENSITIVITY_NAMES
from clipper_sources import QUALITIES
from youtube_upload import PRIVACY, YouTubeError
from clipper_common import (  # noqa: F401
    STATE,
    PERMISSIONS,
    THUMB,
    OWN_SOURCES,
    foreign_channels,
    _Bridge,
    open_path,
    SourceRow,
)


class ClipperPrefsMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Preferencias
    # ------------------------------------------------------------------
    def create_settings_page(self):
        body, lay = ui.page_body()

        det = ui.Panel("Cuándo cortar")
        self.chk_auto = QCheckBox("Cortar solo cuando explota el chat")
        self.chk_auto.setChecked(bool(self.cfg.get("auto", True)))
        self.chk_auto.toggled.connect(lambda v: self._set("auto", bool(v)))
        self.chk_voice = QCheckBox("Y con los picos en la voz")
        self.chk_voice.setChecked(bool(self.cfg.get("voice", True)))
        self.chk_voice.toggled.connect(lambda v: self._set("voice", bool(v)))
        self.seg_sens = ui.Segmented(SENSITIVITY_NAMES, self.cfg.get("sensitivity", "normal"))
        self.seg_sens.changed.connect(lambda k: self._set("sensitivity", k))
        form = ui.FormGrid()
        form.add_row("", self.chk_auto)
        form.add_row("", self.chk_voice, hint="Gritos y carcajadas: el stream suena mucho más fuerte que lo "
                                               "normal en las frecuencias de la voz. Canales de Kick y VODs.")
        form.add_row("Sensibilidad", self.seg_sens,
                     hint="Alta corta más seguido (y algunos clips van a ser flojos); baja, solo lo muy fuerte.")
        form.add_row("Largo", self._spin("duration", 15, 120, " s"))
        form.add_row("Después", self._spin("after", 2, 40, " s"),
                     hint="El resto del clip es lo que pasó antes (lo que provocó la reacción).")
        form.add_row("Entre dos picos", self._spin("cooldown", 10, 600, " s"),
                     hint="Espera mínima para cortar otro pico de chat del mismo canal.")
        det.add(form)

        vid = ui.Panel("Video y carpeta")
        self.cb_def_quality = QComboBox()
        for key, text in QUALITIES:
            self.cb_def_quality.addItem(text, key)
        self.cb_def_quality.setCurrentIndex(max(0, self.cb_def_quality.findData(self.cfg.get("quality", "best"))))
        self.cb_def_quality.currentIndexChanged.connect(lambda *_: self._set("quality",
                                                                              self.cb_def_quality.currentData()))
        self.lbl_folder = ui.CopyField(self.library.folder)
        form = ui.FormGrid()
        form.add_row("Calidad", self.cb_def_quality, hint="Para los canales que sumes de ahora en más.")
        form.add_row("Hacia atrás", self._spin("buffer", 60, 600, " s"),
                     hint="Cuánto del stream se guarda para poder cortar. Tiene que ser más que el largo del clip.")
        form.add_row("Carpeta", self.lbl_folder)
        form.add_row("Borrar viejos", self._spin("keep_days", 0, 365, " días"),
                     hint="Los clips de más días se borran solos, salvo favoritos y exportados. 0 = nunca.")
        vid.add(form)
        vid.add(ui.button_row(
            ui.button("Cambiar carpeta", on_click=self._pick_folder),
            ui.button("Abrir", "ghost", on_click=lambda: open_path(self.library.folder)),
        ))
        encs = [render.ENCODER_NAMES.get(e, e) for e in render.encoders()] if render.ffmpeg_bin() else []
        if render.ffmpeg_bin():
            vid.add(ui.note(f"Para exportar se usa {encs[0]}" + (f" (si falla, {encs[-1]})." if len(encs) > 1 else ".")))
        else:
            vid.add(ui.note("Falta ffmpeg: sin él no se puede cortar ni exportar. Instalalo con "
                            "«winget install Gyan.FFmpeg» y reabrí la app."))

        own_cfg = self.cfg.setdefault("own", {})
        own = ui.Panel("Mi stream", actions=[self.hub.status_badge("obs")])
        self.chk_own = QCheckBox("Clipear mi stream")
        self.chk_own.setChecked(bool(own_cfg.get("enabled")))
        self.chk_own.toggled.connect(lambda v: self.engine.set_own(self.hub.obs_controller, bool(v)))
        self.cb_perm = QComboBox()
        for key, text in PERMISSIONS:
            self.cb_perm.addItem(text, key)
        self.cb_perm.setCurrentIndex(max(0, self.cb_perm.findData(own_cfg.get("permission", "mods"))))
        self.cb_perm.currentIndexChanged.connect(lambda *_: self._set_own("permission", self.cb_perm.currentData()))
        self.inp_cmd = QLineEdit(own_cfg.get("command", "!clip"))
        self.inp_cmd.editingFinished.connect(lambda: self._set_own("command", self.inp_cmd.text().strip() or "!clip"))
        checks = []
        for key, text in (("alerts", "Regalos y donaciones"), ("raid", "Raids"),
                          ("chaos", "Efectos del Chaos Mod"),
                          ("delete_replay", "Borrar el replay de OBS")):
            chk = QCheckBox(text)
            chk.setChecked(bool(own_cfg.get(key, key != "chaos")))
            chk.toggled.connect(lambda v, k=key: self._set_own(k, bool(v)))
            checks.append(chk)
        form = ui.FormGrid()
        form.add_row("", self.chk_own, hint="Con el replay buffer de OBS.")
        form.add_row("Retraso", self._spin_own("delay", 0, 30, " s"),
                     hint="Lo que tarda tu stream en llegar a la gente: el clip se corre eso hacia atrás "
                          "cuando lo marca el chat.")
        form.add_row("Comando", self.inp_cmd)
        form.add_row("Pueden usarlo", self.cb_perm)
        form.add_row("Espera", self._spin_own("cooldown", 5, 600, " s"), hint="Entre dos usos del comando.")
        form.add_row("Regalos desde", self._spin_own("min_gift", 1, 500, " subs"),
                     hint="También vale para los canales que vigilás.")
        form.add_row("Donación desde", self._spin_own("min_donation", 0, 100000, ""),
                     hint="0 = las donaciones no cortan.")
        form.add_row("Cortan", ui.column(*checks, stretch_end=False, spacing=6), align_top=True)
        own.add(form)
        self.lbl_obs = ui.status_text()
        own.add(ui.button_row(ui.button("Encender replay buffer", on_click=self._start_replay)))
        own.add(self.lbl_obs)
        own.add(ui.note("En OBS: Ajustes → Salida → Búfer de repetición, activarlo con un tiempo de 2 minutos o más. "
                        "La conexión con OBS es la del Control Deck."))

        lay.addLayout(ui.columns([det, vid], [own, self._youtube_panel()], stretches=[1, 1]))
        return body

    def _youtube_panel(self):
        yt_cfg = self.cfg.setdefault("youtube", {})
        yt = ui.Panel("YouTube")
        self.lbl_yt = ui.label("", "muted", wrap=True)
        self.lbl_yt.setMinimumWidth(10)
        yt.add(self.lbl_yt)
        self.btn_yt_file = ui.button("Elegir credenciales", on_click=self._pick_yt_client)
        self.btn_yt_connect = ui.button("Conectar", "primary", on_click=self._connect_youtube)
        self.btn_yt_disconnect = ui.button("Desconectar", "ghost", on_click=self._disconnect_youtube)
        yt.add(ui.button_row(self.btn_yt_file, self.btn_yt_connect, self.btn_yt_disconnect))
        self.lbl_yt_status = ui.status_text()
        yt.add(self.lbl_yt_status)
        self.cb_privacy = QComboBox()
        for key, text in PRIVACY:
            self.cb_privacy.addItem(text, key)
        self.cb_privacy.setCurrentIndex(max(0, self.cb_privacy.findData(yt_cfg.get("privacy", "private"))))
        self.cb_privacy.currentIndexChanged.connect(lambda *_: self._set_yt("privacy", self.cb_privacy.currentData()))
        self.inp_yt_desc = QPlainTextEdit(yt_cfg.get("description", ""))
        self.inp_yt_desc.setPlaceholderText("Descripción de los videos (opcional)")
        self.inp_yt_desc.setFixedHeight(64)
        self.inp_yt_desc.textChanged.connect(lambda: self._set_yt("description", self.inp_yt_desc.toPlainText()))
        self.chk_shorts = QCheckBox("Sumar #Shorts a la descripción")
        self.chk_shorts.setChecked(bool(yt_cfg.get("shorts_tag", True)))
        self.chk_shorts.toggled.connect(lambda v: self._set_yt("shorts_tag", bool(v)))
        form = ui.FormGrid()
        form.add_row("Se publican", self.cb_privacy, hint="Privado: los revisás en YouTube Studio antes de "
                                                          "hacerlos públicos.")
        form.add_row("Descripción", self.inp_yt_desc, align_top=True)
        form.add_row("", self.chk_shorts)
        yt.add(form)
        yt.add(ui.note("Hace falta un proyecto propio de Google Cloud (gratis, una vez): los pasos están en "
                       "la Ayuda. YouTube toma como Short un video vertical de hasta 3 minutos."))
        self._sync_youtube()
        return yt

    def _sync_youtube(self):
        if not hasattr(self, "lbl_yt"):
            return
        yt = self.youtube
        if yt.connected:
            self.lbl_yt.setText(f"Conectado a {yt.channel or 'tu canal'}.")
        elif yt.has_client:
            self.lbl_yt.setText("Credenciales cargadas. Falta conectar tu cuenta.")
        else:
            self.lbl_yt.setText("Sin conectar. Primero elegí el archivo de credenciales de Google Cloud.")
        waiting = getattr(self, "_yt_wait", None) is not None
        self.btn_yt_connect.setText("Cancelar" if waiting else ("Volver a conectar" if yt.connected else "Conectar"))
        self.btn_yt_connect.setEnabled(yt.has_client)
        self.btn_yt_disconnect.setVisible(yt.connected and not waiting)
        self.btn_yt_file.setEnabled(not waiting)
        for w in (getattr(self, "btn_upload", None), getattr(self, "chk_batch_upload", None)):
            if w is not None:
                w.setVisible(yt.connected)

    def _pick_yt_client(self):
        path, _ = QFileDialog.getOpenFileName(self.hub, "Credenciales de Google Cloud", os.path.expanduser("~"),
                                              "Credenciales (*.json)")
        if not path:
            return
        try:
            self.youtube.set_client(path)
        except YouTubeError as e:
            ui.set_status_text(self.lbl_yt_status, "error", str(e))
            return
        ui.set_status_text(self.lbl_yt_status, "ok", "Credenciales cargadas. Ahora tocá Conectar.")
        self._sync_youtube()

    def _connect_youtube(self):
        import threading
        if getattr(self, "_yt_wait", None) is not None:
            self._yt_wait.set()
            return
        self._yt_wait = threading.Event()
        cancel = self._yt_wait
        ui.set_status_text(self.lbl_yt_status, "idle", "Se abrió el navegador: elegí tu cuenta y dale permiso…")
        self._sync_youtube()

        def done(result):
            self._yt_wait = None
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_yt_status, "error", str(result))
            else:
                ui.set_status_text(self.lbl_yt_status, "ok", f"Listo: conectado a {result or 'tu canal'}.")
            self._sync_youtube()
        self.bridge.run(lambda: self.youtube.authorize(cancel=cancel), done)

    def _disconnect_youtube(self):
        self.bridge.run(self.youtube.disconnect, lambda _r: (
            ui.set_status_text(self.lbl_yt_status, "idle", "Cuenta desconectada."), self._sync_youtube()))

    def _set_yt(self, key, value):
        self.cfg.setdefault("youtube", {})[key] = value
        self._save()

    def _set(self, key, value):
        self.cfg[key] = value
        self.engine.apply_settings()
        self._save()

    def _set_own(self, key, value):
        self.cfg.setdefault("own", {})[key] = value
        self._save()

    def _spin(self, key, lo, hi, suffix):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int(self.cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: self._set(key, int(v)))
        return sp

    def _spin_own(self, key, lo, hi, suffix):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int((self.cfg.get("own") or {}).get(key, lo)))
        sp.valueChanged.connect(lambda v: self._set_own(key, int(v)))
        return sp

    def _pick_folder(self):
        path = QFileDialog.getExistingDirectory(self.hub, "Carpeta de los clips", self.library.folder)
        if not path:
            return
        if self.current:
            self._close_editor_clip()
        self.cfg["folder"] = path
        self._save()
        self.library.set_folder(path)
        self.lbl_folder.setText(self.library.folder)
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()

    def _start_replay(self):
        obs = self.hub.obs_controller
        ok, msg = obs.start_replay_buffer()
        if not ok and ("not configured" in msg.lower() or "not available" in msg.lower()):
            msg = "OBS no tiene el búfer de repetición activado en Ajustes → Salida."
        ui.set_status_text(self.lbl_obs, "ok" if ok else "error", msg)

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué hace")
        doc.paragraph("El Clipper mira directos de Kick (de cualquier canal, o el tuyo con OBS), encuentra los "
                      "mejores momentos y los corta en clips. Después los editás acá mismo: recortar, pasar a "
                      "vertical para TikTok, Shorts o Reels, título y subtítulos automáticos.")
        doc.heading("Canales de Kick")
        doc.steps([
            "En **En vivo**, escribí el nombre del canal (o pegá su link) y tocá **Vigilar canal**.",
            "La app guarda los últimos minutos del stream y lee su chat. Cuando el chat explota (muchos más "
            "mensajes que lo normal, risas, «clip»…) corta un clip solo.",
            "También escucha el stream: cuando suena entre lo más fuerte de todo lo que lleva (un grito, una "
            "carcajada) corta otro. Necesita unos 5 minutos escuchando para saber qué es lo normal.",
            "También podés tocar **Clip ahora** cuando veas algo bueno: el clip incluye lo que pasó antes.",
            "Los clips aparecen en **Clips**, con el chat de ese momento.",
        ])
        doc.heading("Tu stream")
        doc.steps([
            "En OBS: Ajustes → Salida → Búfer de repetición, activalo (2 minutos o más) y encendelo.",
            "Conectá OBS en **Control Deck → Conexión OBS**.",
            "En **Preferencias** del Clipper, prendé **Clipear mi stream**.",
            "Cortan clips: los picos de tu chat, `!clip` (de los mods, o de quien elijas), los regalos y "
            "donaciones grandes, las raids y la acción **Clipper: clip ahora** del Control Deck.",
        ])
        doc.heading("VODs")
        doc.steps([
            "En **VODs**, escribí el canal (o pegá el link de un VOD) y tocá **Ver VODs**.",
            "Elegí un VOD, cuántos momentos querés y tocá **Buscar momentos**.",
            "La app mide el chat de todo el stream y escucha el audio para encontrar gritos y "
            "carcajadas. Un pico de chat y un grito que caen juntos son un mismo momento, y vale más.",
            "Con **Todos los momentos fuertes** corta cada uno que valga la pena, sin un número fijo "
            "(en 12 horas de Spreen, unos 80). Un VOD de 12 horas tarda unos 15 minutos en total.",
            "Los clips aparecen en **Clips**, con el chat de ese momento y la hora del VOD.",
        ])
        doc.heading("Editor")
        doc.bullets([
            "Arrastrá las manijas de la línea de tiempo para dejar solo lo bueno.",
            "**Vertical: cámara arriba y juego abajo** necesita que marques la cámara sobre el cuadro "
            "(queda guardada para los próximos clips del mismo canal).",
            "**Transcribir** escucha el clip en tu compu (faster-whisper) y arma los subtítulos; "
            "podés corregir el texto antes de exportar.",
            "Lo exportado queda en la carpeta `exportados`, listo para subir.",
        ])
        doc.heading("Exportar varios")
        doc.bullets([
            "En **Clips**, elegí varios con Ctrl o Shift + clic y tocá **Exportar**.",
            "Cada uno sale con lo que tenga editado. Si nunca lo abriste: el formato por defecto, la cámara "
            "marcada de su canal y subtítulos automáticos (los transcribe solo).",
        ])
        doc.heading("Subir a YouTube")
        doc.steps([
            "Entrá a **console.cloud.google.com** y creá un proyecto (es gratis).",
            "En **APIs y servicios → Biblioteca**, habilitá **YouTube Data API v3**.",
            "En **Pantalla de consentimiento de OAuth**: tipo **Externo**, y sumá tu cuenta de Google como "
            "usuario de prueba.",
            "En **Credenciales → Crear credenciales → ID de cliente de OAuth**, elegí **App de escritorio** y "
            "descargá el archivo JSON.",
            "En **Preferencias** del Clipper: **Elegir credenciales** (ese archivo) y **Conectar**.",
        ])
        doc.bullets([
            "Mientras el proyecto está en prueba, Google vence el permiso a los 7 días. Para que no venza, "
            "en la pantalla de consentimiento tocá **Publicar app** (aparece un aviso de app sin verificar: "
            "es la tuya).",
            "YouTube deja subir hasta 100 videos por día. Un video vertical de hasta 3 minutos sale como Short.",
            "La cuenta conectada se guarda en tu usuario de Windows, no en los ajustes ni en las copias.",
        ])
        doc.note("Los clips de otros canales son contenido de ese streamer: para publicarlos o monetizarlos, "
                 "pedile permiso (muchos tienen programas de clippers). La música del stream puede traer "
                 "reclamos de derechos de autor.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def shutdown(self):
        if getattr(self, "player", None) is not None:
            self.player.stop()
        self.queue.cancel()
        if self.vod_job is not None:
            self.vod_job.cancel()
        shutil.rmtree(self.tmp, ignore_errors=True)
