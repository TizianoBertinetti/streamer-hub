"""Clipper → Editor: recortar, zonas, textos, subtítulos y exportar un clip."""
from __future__ import annotations

import os
import sys
import time

from PySide6.QtCore import QProcess, Qt, QUrl
from PySide6.QtGui import QKeySequence, QPixmap, QShortcut
from PySide6.QtWidgets import (
    QCheckBox, QComboBox, QLabel, QLineEdit, QPlainTextEdit, QProgressBar, QSizePolicy, QSlider,
)

import clip_export
import clip_render as render
import clip_subs as subs
from hub_paths import PIP_USER
import ui_kit as ui
from clip_widgets import RegionPicker, TrimBar, VideoView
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


class ClipperEditorMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Editor
    # ------------------------------------------------------------------
    def create_editor_page(self):
        body, lay = ui.page_body()
        video = self._editor_clip_panel(body)
        export = self._editor_export_panel()
        fmt = self._editor_format_panel()
        texts = self._editor_texts_panel()

        lay.addLayout(ui.columns([video], [export], stretches=[3, 2]))
        lay.addLayout(ui.columns([fmt], [texts], stretches=[1, 1]))
        self._fill_editor_combo()
        self._load_editor_defaults()
        self._sync_zones()
        self._sync_whisper()
        self._set_editor_enabled(False)
        if self.library.clips:
            self.open_in_editor(self.library.clips[0]["id"])
        return body

    def _editor_clip_panel(self, body):
        from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer

        self.cb_clip = QComboBox()
        self.cb_clip.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.cb_clip.activated.connect(lambda i: self.open_in_editor(self.cb_clip.itemData(i)))

        video = ui.Panel("Clip")
        video.add(self.cb_clip)
        self.seg_view = ui.Segmented((("result", "Cómo va a salir"), ("source", "Como se grabó")), "result")
        self.seg_view.changed.connect(lambda k: self.video.set_result(k == "result"))
        video.add(self.seg_view)
        self.video = VideoView()
        self.player = QMediaPlayer()
        self.audio = QAudioOutput()
        self.audio.setVolume(0.8)
        self.player.setAudioOutput(self.audio)
        self.player.setVideoOutput(self.video.sink)
        self.player.positionChanged.connect(self._on_position)
        self.player.mediaStatusChanged.connect(self._on_media_status)
        self.player.playbackStateChanged.connect(self._on_play_state)
        self.trim = TrimBar()
        self.trim.seek.connect(lambda t: self.player.setPosition(int(t * 1000)))
        self.trim.range_changed.connect(self._on_range)
        self.btn_play_pause = ui.button("Reproducir", on_click=self._toggle_play)
        # Los controles van arriba del video: abajo quedaban fuera de la vista con la ventana baja (U-22)
        video.add(ui.button_row(
            ui.button("−1 s", size="small", on_click=lambda: self._nudge(-1)),
            self.btn_play_pause,
            ui.button("+1 s", size="small", on_click=lambda: self._nudge(1)),
            ui.button("Entrada", size="small", on_click=lambda: self._set_mark("in"),
                      tooltip="La entrada del recorte pasa a donde está el cabezal"),
            ui.button("Salida", size="small", on_click=lambda: self._set_mark("out"),
                      tooltip="La salida del recorte pasa a donde está el cabezal"),
            ui.button("Ver recorte", size="small", on_click=self._play_range),
        ))
        video.add(self.video)
        video.add(self.trim)
        self.btn_cut = ui.button("Quitar un tramo desde acá", size="small", on_click=self._mark_cut,
                                 tooltip="Saca un pedazo del medio: marcá dónde empieza y después dónde termina")
        self.btn_uncut = ui.button("Deshacer los tramos quitados", "ghost", "small", on_click=self._clear_cuts)
        video.add(ui.button_row(self.btn_cut, self.btn_uncut))
        for keys, action in (("Space", self._toggle_play), ("Left", lambda: self._nudge(-1)),
                             ("Right", lambda: self._nudge(1)), ("Shift+Left", lambda: self._step(-1)),
                             ("Shift+Right", lambda: self._step(1)), ("I", lambda: self._set_mark("in")),
                             ("O", lambda: self._set_mark("out")), ("X", self._mark_cut)):
            shortcut = QShortcut(QKeySequence(keys), body)
            shortcut.setContext(Qt.WidgetWithChildrenShortcut)
            shortcut.activated.connect(lambda fn=action: self.current and fn())
        video.add(ui.note("Arrastrá las manijas bermellón para recortar. Las rayitas azules son mensajes del "
                          "chat. Los textos acá son aproximados: la vista previa de Exportar es la exacta. "
                          "Teclas: Espacio reproduce, ← → mueven 1 s (con Mayús, un cuadro), I y O marcan "
                          "entrada y salida, X quita un tramo."))
        return video

    def _editor_format_panel(self):
        fmt = ui.Panel("Formato")
        self.cb_layout = QComboBox()
        for key, text in render.LAYOUTS:
            self.cb_layout.addItem(text, key)
        self.cb_layout.currentIndexChanged.connect(self._on_layout)
        fmt.add(self.cb_layout)
        self.seg_region = ui.Segmented((("cam", "Marcar cámara"), ("game", "Marcar juego")), "cam")
        self.seg_region.changed.connect(self._on_region_mode)
        fmt.add(self.seg_region)
        self.picker = RegionPicker()
        self.picker.changed.connect(self._on_region)
        self.picker.mode_picked.connect(self._on_zone_picked)
        fmt.add(self.picker)
        self.btn_grab = ui.button("Usar el cuadro actual", "ghost", "small", on_click=lambda: self._grab_frame())
        self.btn_clear = ui.button("Borrar zona", "ghost", "small", on_click=self._clear_region)
        fmt.add(ui.button_row(self.btn_grab, self.btn_clear))
        self.lbl_zones = ui.note("")
        fmt.add(self.lbl_zones)
        return fmt

    def _editor_texts_panel(self):
        texts = ui.Panel("Textos")
        self.inp_vtitle = QLineEdit()
        self.inp_vtitle.setPlaceholderText("Título arriba (opcional)")
        self.inp_vtitle.textChanged.connect(lambda *_: self._changed_edit(preview=True))
        self.chk_subs = QCheckBox("Subtítulos automáticos")
        self.chk_subs.toggled.connect(lambda *_: self._changed_edit(preview=True))
        self.cb_style = QComboBox()
        for key, text in subs.STYLES:
            self.cb_style.addItem(text, key)
        self.cb_style.currentIndexChanged.connect(lambda *_: self._changed_edit(preview=True))
        self.chk_upper = QCheckBox("En mayúsculas")
        self.chk_upper.toggled.connect(lambda *_: self._changed_edit(preview=True))
        ed = self.cfg.setdefault("editor", {})
        self.cb_lang = QComboBox()
        for key, text in subs.LANGUAGES:
            self.cb_lang.addItem(text, key)
        self.cb_lang.setCurrentIndex(max(0, self.cb_lang.findData(ed.get("language", ""))))
        self.cb_lang.currentIndexChanged.connect(
            lambda *_: (ed.__setitem__("language", self.cb_lang.currentData()), self._save()))
        self.cb_model = QComboBox()
        for key, text in subs.MODELS:
            self.cb_model.addItem(text, key)
        self.cb_model.setCurrentIndex(max(0, self.cb_model.findData(ed.get("model", "small"))))
        self.cb_model.currentIndexChanged.connect(
            lambda *_: (ed.__setitem__("model", self.cb_model.currentData()), self._save()))
        form = ui.FormGrid()
        form.add_row("Título", self.inp_vtitle)
        form.add_row("", self.chk_subs)
        form.add_row("Estilo", self.cb_style)
        form.add_row("", self.chk_upper)
        self.text_sliders = {}
        for key, name, low, high in (("sub_size", "Tamaño", 60, 180), ("sub_pos", "Altura", 2, 90),
                                     ("title_size", "Tamaño del título", 60, 180),
                                     ("title_pos", "Altura del título", 10, 100)):
            sld = QSlider(Qt.Horizontal)
            sld.setRange(low, high)
            sld.valueChanged.connect(lambda _v, k=key: self._on_text_slider(k))
            self.text_sliders[key] = sld
            form.add_row(name, sld)
        form.add_row("", ui.button("Tamaños y alturas normales", "ghost", "small", on_click=self._reset_texts))
        form.add_row("Idioma", self.cb_lang)
        form.add_row("Modelo", self.cb_model)
        texts.add(form)
        self.btn_transcribe = ui.button("Transcribir", on_click=self._transcribe)
        self.btn_install = ui.button("Instalar subtítulos", on_click=self._install_whisper)
        texts.add(ui.button_row(self.btn_transcribe, self.btn_install))
        self.lbl_subs = ui.status_text()
        texts.add(self.lbl_subs)
        self.txt_subs = QPlainTextEdit()
        self.txt_subs.setPlaceholderText("Acá aparece lo que se dijo, una línea por subtítulo. Podés corregirlo.")
        self.txt_subs.setFixedHeight(120)
        self.txt_subs.textChanged.connect(lambda: self._changed_edit(preview=True, text=True))
        texts.add(self.txt_subs)
        return texts

    def _editor_export_panel(self):
        export = ui.Panel("Exportar")
        self.lbl_preview = QLabel()
        self.lbl_preview.setObjectName("clipPreview")
        self.lbl_preview.setAlignment(Qt.AlignCenter)
        self.lbl_preview.setMinimumHeight(370)
        self.lbl_preview.setText("Vista previa")
        export.add(self.lbl_preview)
        self.cb_equality = QComboBox()
        self.cb_equality.addItem("Alta", "alta")
        self.cb_equality.addItem("Media (archivo más chico)", "media")
        self.cb_equality.setCurrentIndex(max(0, self.cb_equality.findData(
            (self.cfg.get("editor") or {}).get("quality", "alta"))))
        self.cb_equality.currentIndexChanged.connect(
            lambda *_: (self.cfg["editor"].__setitem__("quality", self.cb_equality.currentData()), self._save()))
        form = ui.FormGrid()
        form.add_row("Calidad", self.cb_equality)
        ed = self.cfg.setdefault("editor", {})
        self.chk_norm = QCheckBox("Volumen parejo")
        self.chk_norm.setToolTip("Lleva el sonido al nivel que usan TikTok y YouTube: ni muy bajo ni saturado")
        self.chk_norm.setChecked(bool(ed.get("norm", True)))
        self.chk_norm.toggled.connect(lambda v: (ed.__setitem__("norm", bool(v)), self._save()))
        self.chk_fade = QCheckBox("El sonido entra y sale suave")
        self.chk_fade.setChecked(bool(ed.get("fade", False)))
        self.chk_fade.toggled.connect(lambda v: (ed.__setitem__("fade", bool(v)), self._save()))
        form.add_row("", self.chk_norm)
        form.add_row("", self.chk_fade)
        export.add(form)
        self.btn_export = ui.button("Exportar", "primary", on_click=self._export_clip)
        self.btn_upload = ui.button("Subir a YouTube", on_click=lambda: self._export_clip(upload=True),
                                    tooltip="Exporta y sube a la cuenta conectada en Preferencias")
        self.btn_open_export = ui.button("Abrir carpeta", "ghost", on_click=lambda: open_path(
            self.library.exports_dir()))
        export.add(ui.button_row(self.btn_export, self.btn_upload, self.btn_open_export))
        self.bar_export = QProgressBar()
        self.bar_export.setRange(0, 100)
        self.bar_export.setTextVisible(False)
        self.bar_export.setFixedHeight(6)
        self.bar_export.hide()
        export.add(self.bar_export)
        self.lbl_export = ui.status_text()
        export.add(self.lbl_export)
        return export

    def _set_editor_enabled(self, on):
        for w in (self.trim, self.btn_play_pause, self.cb_layout, self.seg_region, self.picker, self.inp_vtitle,
                  self.chk_subs, self.cb_style, self.chk_upper, self.btn_transcribe, self.txt_subs,
                  self.btn_export, self.btn_upload, self.cb_lang, self.cb_model, self.seg_view, self.btn_cut,
                  self.btn_uncut,
                  *self.text_sliders.values()):
            w.setEnabled(on)
        self.btn_upload.setVisible(self.youtube.connected)

    def _load_editor_defaults(self):
        ed = self.cfg.get("editor") or {}
        self.cb_layout.setCurrentIndex(max(0, self.cb_layout.findData(ed.get("layout", "cam_top"))))
        self.cb_style.setCurrentIndex(max(0, self.cb_style.findData(ed.get("style", "karaoke"))))
        self.chk_subs.setChecked(bool(ed.get("subs", True)))
        self.chk_upper.setChecked(bool(ed.get("upper", False)))

    def _fill_editor_combo(self):
        if not hasattr(self, "cb_clip"):
            return
        self.cb_clip.blockSignals(True)
        self.cb_clip.clear()
        for clip in self.library.clips:
            when = time.strftime("%d/%m %H:%M", time.localtime(clip.get("t") or 0))
            self.cb_clip.addItem(f"{self.clip_title(clip)}  ({when})", clip["id"])
        if self.current:
            self.cb_clip.setCurrentIndex(max(0, self.cb_clip.findData(self.current["id"])))
        else:
            self.cb_clip.setCurrentIndex(-1)
            self.cb_clip.setPlaceholderText("Elegí un clip para editar")
        self.cb_clip.blockSignals(False)

    def _regions_for(self, clip):
        regions = (self.cfg.get("regions") or {}).get(clip.get("source", ""), {})
        edit = clip.get("edit") or {}
        return [edit.get(k, regions.get(k)) for k in ("cam", "game", "crop")]

    def open_in_editor(self, clip_id):
        clip = self.library.get(clip_id)
        if not clip or not hasattr(self, "player"):
            return
        self._save_edit()
        self.current = clip
        path = self.library.file(clip)
        self.info = render.probe(path) or {}
        dur = float(self.info.get("duration") or clip.get("duration") or 0)
        edit = clip.get("edit") or {}
        self._loading = True
        self.trim.set_clip(dur, float(edit.get("in", 0)), float(edit.get("out", dur) or dur),
                           [c.get("t", 0) for c in clip.get("chat", [])])
        self._cut_from = None
        self._sync_cuts(edit.get("cuts") or [])
        if edit.get("layout"):
            self.cb_layout.setCurrentIndex(max(0, self.cb_layout.findData(edit["layout"])))
        else:
            self._load_editor_defaults()
        self.inp_vtitle.setText(edit.get("title", ""))
        if "subs" in edit:
            self.chk_subs.setChecked(bool(edit["subs"]))
        self.picker.set_regions(*self._regions_for(clip))
        self._load_text_sliders(edit)
        self._sync_zones()
        words = edit.get("words")
        if edit.get("subs_text") is not None:
            self.txt_subs.setPlainText(edit["subs_text"])
        elif words:
            self.txt_subs.setPlainText(subs.groups_text(subs.group_words(words)))
        else:
            self.txt_subs.clear()
        ui.set_status_text(self.lbl_subs, "ok" if words else "idle",
                           "Transcripto." if words else "Sin transcribir.")
        self._loading = False
        self._sync_view()
        self._fresh_source = True
        self.player.setSource(QUrl.fromLocalFile(path))
        self.player.setPosition(int(float(edit.get("in", 0)) * 1000))
        self._fill_editor_combo()
        self._set_editor_enabled(True)
        self._sync_whisper()
        ui.set_status_text(self.lbl_export, "idle", "")
        self._grab_frame(at=float(edit.get("in", 0)) + min(3.0, dur / 2))

    def _close_editor_clip(self):
        self.player.stop()
        self.player.setSource(QUrl())
        self.video.clear()
        self.current = None
        self.picker.set_image(QPixmap())
        self.lbl_preview.setPixmap(QPixmap())
        self.lbl_preview.setText("Vista previa")
        self._set_editor_enabled(False)

    # --- Reproducción ---
    def _toggle_play(self):
        from PySide6.QtMultimedia import QMediaPlayer
        if self.player.playbackState() == QMediaPlayer.PlayingState:
            self.player.pause()
        else:
            self._stop_at = None
            self.player.play()

    def _play_range(self):
        self._stop_at = self.trim.out_t
        self.player.setPosition(int(self.trim.in_t * 1000))
        self.player.play()

    def _on_media_status(self, status):
        from PySide6.QtMultimedia import QMediaPlayer
        if status == QMediaPlayer.LoadedMedia and getattr(self, "_fresh_source", False):
            self._fresh_source = False
            self.player.pause()     # muestra el primer cuadro sin reproducir

    def _on_play_state(self, state):
        from PySide6.QtMultimedia import QMediaPlayer
        self.btn_play_pause.setText("Pausa" if state == QMediaPlayer.PlayingState else "Reproducir")

    def _on_position(self, ms):
        t = ms / 1000
        self.trim.set_pos(t)
        self.video.set_time(t)
        from PySide6.QtMultimedia import QMediaPlayer
        if self.player.playbackState() == QMediaPlayer.PlayingState:
            for a, b in self.trim.cuts:         # al reproducir, los tramos quitados se saltan
                if a <= t < b - 0.05:
                    self.player.setPosition(int(b * 1000))
                    break
        stop = getattr(self, "_stop_at", None)
        if stop is not None and t >= stop:
            self._stop_at = None
            self.player.pause()

    def _nudge(self, secs):
        self.player.setPosition(max(0, int(self.player.position() + secs * 1000)))

    def _step(self, frames):
        self.player.pause()
        self._nudge(frames / (self.info.get("fps") or 30))

    # --- Quitar tramos del medio ---
    def _sync_cuts(self, cuts):
        self.trim.set_cuts(cuts, getattr(self, "_cut_from", None))
        marking = getattr(self, "_cut_from", None) is not None
        self.btn_cut.setText("…hasta acá" if marking else "Quitar un tramo desde acá")
        self.btn_uncut.setVisible(bool(self.trim.cuts) or marking)

    def _mark_cut(self):
        """Primer toque: dónde empieza el tramo a quitar. Segundo: dónde termina."""
        t = self.player.position() / 1000
        if self._cut_from is None:
            self._cut_from = t
            self._sync_cuts(self.trim.cuts)
            return
        a, b = sorted((self._cut_from, t))
        self._cut_from = None
        cuts = render.clean_cuts(list(self.trim.cuts) + [(round(a, 2), round(b, 2))], self.trim.in_t, self.trim.out_t)
        self._sync_cuts(cuts)
        self._changed_edit(preview=True)

    def _clear_cuts(self):
        self._cut_from = None
        self._sync_cuts([])
        self._changed_edit(preview=True)

    def _set_mark(self, which):
        t = self.player.position() / 1000
        if which == "in":
            self.trim.set_range(min(t, self.trim.out_t - 1), self.trim.out_t)
        else:
            self.trim.set_range(self.trim.in_t, max(t, self.trim.in_t + 1))
        self._on_range(self.trim.in_t, self.trim.out_t)

    def _on_range(self, _a, _b):
        self._changed_edit(preview=True)

    # --- Zonas (cámara y juego) ---
    ZONE_NOTES = {
        "cam_top": "Arrastrá sobre el cuadro para marcar la cámara (va arriba) y el juego (va abajo, acercado "
                   "a lo que marques). Lo oscurecido queda afuera del video.",
        "crop": "Arrastrá sobre el cuadro para marcar lo que querés que se vea: el video se acerca a esa "
                "zona. Sin zona, sale el centro. Lo oscurecido queda afuera del video.",
        "blur": "Este formato muestra el video entero: no usa zonas.",
        "original": "Este formato muestra el video entero: no usa zonas.",
    }

    def _on_layout(self, *_):
        self._sync_zones()
        self._changed_edit(preview=True)

    def _sync_zones(self):
        """Solo se marcan las zonas que usa el formato elegido: cámara y juego, el recorte o ninguna."""
        layout = self.cb_layout.currentData()
        kinds = {"cam_top": ("cam", "game"), "crop": ("crop",)}.get(layout, ())
        self.picker.set_kinds(kinds, getattr(self, "_zone_mode", "cam"))
        self.seg_region.setVisible(len(kinds) > 1)
        self.btn_grab.setVisible(bool(kinds))
        self.btn_clear.setVisible(bool(kinds))
        note = self.ZONE_NOTES.get(layout, "")
        if kinds:
            note += " Quedan guardadas para los próximos clips del mismo canal."
        self.lbl_zones.setText(f"※ {note}")
        self._sync_outline()

    def _sync_outline(self):
        """Marca en el cuadro la parte que de verdad entra en el video (la zona, llevada a su proporción)."""
        w, h = self.info.get("width"), self.info.get("height")
        layout, cam, game, crop = self._layout_args()
        area = render.main_crop(layout, w, h, cam, game, crop) if w and h else None
        self.picker.set_outline([area[0] / w, area[1] / h, area[2] / w, area[3] / h] if area else None)
        self._sync_sub_default()
        self._sync_view()

    def _on_zone_picked(self, kind):
        """Se agarró sobre el cuadro la otra zona: pasa a ser la que se está marcando."""
        self._zone_mode = kind
        self.seg_region.set_current(kind)

    # --- Tamaño y altura de los textos ---
    def _vertical_out(self):
        return self._layout_args()[0] != "original"

    def _load_text_sliders(self, edit):
        """Lo guardado en el clip o, si no, lo de por defecto. La altura de los subtítulos sin tocar
        (None) sigue a la normal del formato."""
        ed = self.cfg.get("editor") or {}
        get = lambda k: edit.get(k, ed.get(k))
        self._sub_pos_set = get("sub_pos") is not None
        loading, self._loading = getattr(self, "_loading", False), True
        self.text_sliders["sub_size"].setValue(int(get("sub_size") or 100))
        self.text_sliders["title_size"].setValue(int(get("title_size") or 100))
        title_pos = get("title_pos")
        self.text_sliders["title_pos"].setValue(100 - int(subs.TITLE_POS if title_pos is None else title_pos))
        if self._sub_pos_set:
            self.text_sliders["sub_pos"].setValue(int(get("sub_pos")))
        self._loading = loading
        self._sync_sub_default()

    def _sync_sub_default(self):
        if getattr(self, "_sub_pos_set", False) or not hasattr(self, "text_sliders"):
            return
        loading, self._loading = getattr(self, "_loading", False), True
        self.text_sliders["sub_pos"].setValue(subs.SUB_POS[self._vertical_out()])
        self._loading = loading

    def _on_text_slider(self, key):
        if getattr(self, "_loading", False):
            return
        if key == "sub_pos":
            self._sub_pos_set = True
        self._changed_edit(preview=True)

    def _reset_texts(self):
        self._load_text_sliders({k: None for k in subs.TEXT_KEYS} | {"sub_size": 100, "title_size": 100})
        self._changed_edit(preview=True)

    def _text_opts(self):
        s = self.text_sliders
        return {"sub_size": s["sub_size"].value(), "title_size": s["title_size"].value(),
                "sub_pos": s["sub_pos"].value() if getattr(self, "_sub_pos_set", False) else None,
                "title_pos": 100 - s["title_pos"].value()}      # el deslizador sube hacia la derecha

    def _groups(self):
        """Los subtítulos del clip abierto (con lo corregido a mano), o [] si no van."""
        edit = (self.current or {}).get("edit") or {}
        words = edit.get("words")
        if not (self.current and self.chk_subs.isChecked() and words):
            return []
        groups = subs.group_words(words)
        typed = self.txt_subs.toPlainText()
        if edit.get("subs_text") is not None or typed.strip():
            groups = subs.apply_text(groups, typed)
        return groups

    def _sync_view(self):
        """Pasa al reproductor lo que hace falta para mostrar en vivo cómo va a salir el video."""
        if not hasattr(self, "txt_subs"):
            return
        self.video.set_layout(*self._layout_args())
        self.video.set_texts(self._groups(), self.inp_vtitle.text().strip(), self.cb_style.currentData(),
                             self.chk_upper.isChecked(), self._text_opts())

    def _on_region_mode(self, mode):
        self._zone_mode = mode
        self.picker.mode = mode
        self.picker.update()

    def _on_region(self, kind, rect):
        if not self.current:
            return
        regions = self.cfg.setdefault("regions", {}).setdefault(self.current.get("source", ""), {})
        regions[kind] = rect
        edit = dict(self.current.get("edit") or {})
        edit[kind] = rect
        self.current["edit"] = edit
        self._save()
        self._sync_outline()
        self._changed_edit(preview=True)

    def _clear_region(self):
        if not self.current or not self.picker.mode:
            return
        kind = self.picker.mode
        self.picker.regions[kind] = None
        self.picker.update()
        (self.cfg.setdefault("regions", {}).setdefault(self.current.get("source", ""), {})).pop(kind, None)
        edit = dict(self.current.get("edit") or {})
        edit[kind] = None
        self.current["edit"] = edit
        self._save()
        self._sync_outline()
        self._changed_edit(preview=True)

    def _grab_frame(self, at=None):
        if not self.current:
            return
        src = self.library.file(self.current)
        at = self.player.position() / 1000 if at is None else at
        dest = os.path.join(self.tmp, "frame.png")
        clip_id = self.current["id"]

        def done(ok):
            if ok is True and self.current and self.current["id"] == clip_id:
                self.picker.set_image(QPixmap(dest))
                self._preview_timer.start()
        self.bridge.run(lambda: render.frame_png(src, dest, at), done)

    # --- Guardar lo editado ---
    def _changed_edit(self, preview=False, text=False):
        if getattr(self, "_loading", False) or not self.current:
            return
        if text:
            self._subs_text_dirty = True
        self._sync_view()
        self._edit_timer.start()
        if preview:
            self._preview_timer.start()

    def _current_edit(self):
        edit = dict(self.current.get("edit") or {})
        edit.update({"in": round(self.trim.in_t, 2), "out": round(self.trim.out_t, 2),
                     "layout": self.cb_layout.currentData(), "title": self.inp_vtitle.text().strip(),
                     "subs": self.chk_subs.isChecked()})
        edit.update({k: self.picker.regions.get(k) for k in ("cam", "game", "crop")})
        edit.update(self._text_opts())
        edit["cuts"] = [list(c) for c in self.trim.cuts]
        if getattr(self, "_subs_text_dirty", False):
            edit["subs_text"] = self.txt_subs.toPlainText()
        return edit

    def _save_edit(self):
        self._edit_timer.stop()
        if not self.current or not hasattr(self, "trim"):
            return
        edit = self._current_edit()
        self._subs_text_dirty = False
        self.library.update(self.current["id"], edit=edit)
        ed = self.cfg.setdefault("editor", {})
        ed.update({"layout": edit["layout"], "subs": edit["subs"], "style": self.cb_style.currentData(),
                   "upper": self.chk_upper.isChecked()})
        ed.update(self._text_opts())
        self._save()

    # --- Textos y vista previa ---
    def _ass(self, start, end, w, h):
        """Escribe el .ass del tramo [start, end] y devuelve su nombre (None si no hay textos)."""
        edit = self._current_edit()
        typed = self.txt_subs.toPlainText()
        text = typed if edit.get("subs_text") is not None or typed.strip() else None
        return clip_export.write_ass(edit, start, end, w, h, self.tmp, self.cb_style.currentData(),
                                     self.chk_upper.isChecked(), text=text, opts=self._text_opts())

    def _layout_args(self):
        layout = self.cb_layout.currentData()
        cam, game, crop = (self.picker.regions.get(k) for k in ("cam", "game", "crop"))
        if layout == "cam_top" and not cam:
            layout, crop = "crop", None     # sin cámara marcada no hay qué poner arriba: se ve el juego
        return layout, cam, game, crop

    def _render_preview(self):
        if not self.current or not self.info.get("width"):
            return
        src = self.library.file(self.current)
        layout, cam, game, crop = self._layout_args()
        w, h = self.info["width"], self.info["height"]
        ow, oh = render.output_size(layout, w, h)
        at = min(max(self.player.position() / 1000, self.trim.in_t), self.trim.out_t)
        ass = self._ass(at, at + 5, ow, oh)
        dest = os.path.join(self.tmp, "preview.png")
        width = 200 if oh > ow else 330

        wanted = self.cb_layout.currentData()

        def done(result):
            ok = isinstance(result, tuple) and result[0]
            if ok and self.current:
                self.lbl_preview.setPixmap(QPixmap(dest))
            elif self.current:
                self.lbl_preview.setText("No se pudo armar la vista previa")
            if self.current and not self.queue.busy:
                if wanted == "cam_top" and layout != "cam_top":
                    ui.set_status_text(self.lbl_export, "warn", "Marcá la cámara sobre el cuadro: mientras "
                                                                "tanto se usa el recorte del centro.")
                elif self.lbl_export.property("state") == "warn":
                    ui.set_status_text(self.lbl_export, "idle", "")
        self.bridge.run(lambda: render.preview_frame(src, dest, at, layout, w, h, cam, game, ass,
                                                     cwd=self.tmp, width=width, crop=crop), done)

    # --- Subtítulos ---
    def _sync_whisper(self):
        if not hasattr(self, "btn_install"):
            return
        ok = subs.available()
        self.btn_install.setVisible(not ok)
        self.btn_transcribe.setVisible(ok)
        if not ok:
            ui.set_status_text(self.lbl_subs, "warn",
                               "Para los subtítulos automáticos falta instalar faster-whisper (una vez).")

    def _install_whisper(self):
        self.btn_install.setEnabled(False)
        ui.set_status_text(self.lbl_subs, "idle", "Instalando faster-whisper… (puede tardar unos minutos)")
        proc = QProcess()
        self._pip = proc
        proc.setProgram(sys.executable.replace("pythonw.exe", "python.exe"))
        proc.setArguments(["-m", "pip", "install", *PIP_USER, "faster-whisper"])

        def finished(code, _status):
            self.btn_install.setEnabled(True)
            if code == 0:
                import importlib
                importlib.invalidate_caches()
                ui.set_status_text(self.lbl_subs, "ok", "Listo. La primera transcripción baja el modelo (~500 MB).")
            else:
                err = bytes(proc.readAllStandardError()).decode("utf-8", "replace").strip().splitlines()
                ui.set_status_text(self.lbl_subs, "error", "No se pudo instalar: " + (err[-1] if err else str(code)))
            self._sync_whisper()
        proc.finished.connect(finished)
        proc.start()

    def _transcribe(self):
        if not self.current:
            return
        clip = self.current
        path = self.library.file(clip)
        model = (self.cfg.get("editor") or {}).get("model", "small")
        language = (self.cfg.get("editor") or {}).get("language", "")
        self.btn_transcribe.setEnabled(False)
        ui.set_status_text(self.lbl_subs, "idle", "Transcribiendo… (la primera vez baja el modelo)")
        started = time.time()

        def done(result):
            self.btn_transcribe.setEnabled(True)
            if isinstance(result, Exception):
                ui.set_status_text(self.lbl_subs, "error", f"No se pudo transcribir: {result}")
                return
            edit = dict(clip.get("edit") or {})
            edit["words"] = result
            edit.pop("subs_text", None)
            self.library.update(clip["id"], edit=edit)
            if self.current and self.current["id"] == clip["id"]:
                self._loading = True
                self.txt_subs.setPlainText(subs.groups_text(subs.group_words(result)))
                self._loading = False
                self._subs_text_dirty = False
                self._sync_view()
                n = len(result)
                ui.set_status_text(self.lbl_subs, "ok" if n else "warn",
                                   f"{n} palabras en {time.time() - started:.0f} s." if n
                                   else "No se escuchó a nadie hablar.")
                self._preview_timer.start()
        self.bridge.run(lambda: subs.transcribe(path, model, language), done)

    # --- Exportar ---
    def _export_clip(self, upload=False):
        """Exporta el clip abierto (y lo sube, si se pide) por la misma cola que la pestaña Clips."""
        if not self.current:
            return
        self._save_edit()
        if self.current["id"] in self.queue.pending() or self.queue.current == self.current["id"]:
            return
        if not self.info.get("width"):
            ui.set_status_text(self.lbl_export, "error", "No se pudo leer el video del clip.")
            return
        if upload and not self.youtube.connected:
            ui.set_status_text(self.lbl_export, "warn", "Conectá tu cuenta de YouTube en Preferencias.")
            return
        if upload and not self._rights_ok([self.current.get("source_name", "")], "subir"):
            return
        self.btn_export.setEnabled(False)
        self.btn_upload.setEnabled(False)
        busy = self.queue.busy
        self.queue.add([self.current], upload=upload)
        ui.set_status_text(self.lbl_export, "idle", "En cola: primero terminan los otros clips." if busy
                           else "Exportando…")
        self._sync_batch()
