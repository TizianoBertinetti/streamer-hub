"""Pestañas de la sección Ahora suena: qué se reproduce en Windows y cuándo se muestra en OBS.

La lógica vive en media.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

import base64
from datetime import datetime

from PySide6.QtCore import Qt, QUrl
from PySide6.QtGui import QPixmap
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest
from PySide6.QtWidgets import (
    QAbstractItemView,
    QCheckBox,
    QComboBox,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QListWidget,
    QSpinBox,
    QVBoxLayout,
)

import ui_kit as ui
from media import app_name, pick_session

POSITIONS = (("bottom-left", "Abajo a la izquierda"), ("bottom-right", "Abajo a la derecha"),
             ("top-left", "Arriba a la izquierda"), ("top-right", "Arriba a la derecha"),
             ("top", "Arriba al centro"), ("bottom", "Abajo al centro"))
STATUS_NAMES = {"Playing": "sonando", "Paused": "en pausa", "Stopped": "detenido",
                "Changing": "cambiando", "Opened": "abierto", "Closed": "cerrado"}
COVER = 88


class NowPlayingUI:
    """Arma las pestañas de Ahora suena. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.cfg = hub.settings["nowplaying"]
        self.np = hub.nowplaying
        self.watcher = hub.media_watcher
        self.net = QNetworkAccessManager()
        self._cover_key = None
        self.np.track_changed.connect(self._show_track)
        self.np.visible_changed.connect(self._on_visible)
        self.np.log.connect(self._log)
        self.watcher.sessions_changed.connect(self._fill_sessions)

    def _save(self, resend=True):
        self.hub.schedule_settings_save()
        if resend:
            self.np.resend()

    def _check(self, text, key, default=True, parent=None):
        cfg = parent if parent is not None else self.cfg
        cb = QCheckBox(text)
        cb.setChecked(bool(cfg.get(key, default)))
        cb.toggled.connect(lambda v: (cfg.__setitem__(key, v), self._save()))
        return cb

    # ------------------------------------------------------------------
    # Panel
    # ------------------------------------------------------------------
    def create_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()
        now = self._np_now_panel()
        sessions = self._np_sessions_panel()
        log = self._np_log_panel()
        when = self._np_when_panel(cfg)
        src = self._np_sources_panel(cfg)
        look = self._np_look_panel(cfg)
        obs = self._np_obs_panel()

        lay.addLayout(ui.columns([now, sessions, log], [when, src, look, obs], stretches=[1, 1]))
        self._show_track(self.np.track)
        self._fill_sessions(self.watcher.sessions)
        self._on_visible(self.np.visible)
        return body

    def _np_now_panel(self):
        now = ui.Panel("Sonando ahora")
        row = QHBoxLayout()
        row.setSpacing(14)
        self.lbl_cover = QLabel()
        self.lbl_cover.setObjectName("coverArt")
        self.lbl_cover.setFixedSize(COVER, COVER)
        self.lbl_cover.setAlignment(Qt.AlignCenter)
        row.addWidget(self.lbl_cover, 0, Qt.AlignTop)
        info = QVBoxLayout()
        info.setSpacing(3)
        self.lbl_app = ui.caption("")
        self.lbl_title = ui.label("", "trackTitle", wrap=True)
        self.lbl_artist = ui.label("", "muted", wrap=True)
        self.lbl_visible = ui.status_text()
        for w in (self.lbl_app, self.lbl_title, self.lbl_artist, self.lbl_visible):
            info.addWidget(w)
        info.addStretch(1)
        row.addLayout(info, 1)
        now.add(row)
        now.add(ui.button_row(
            ui.button("Mostrar ahora", "primary", on_click=self._show_now),
            ui.button("Ocultar", on_click=self.np.hide),
        ))
        self.lbl_show = ui.status_text()
        now.add(self.lbl_show)
        return now

    def _np_sessions_panel(self):
        sessions = ui.Panel("Detectado en Windows")
        self.list_sessions = QListWidget()
        self.list_sessions.setMinimumHeight(120)
        self.list_sessions.setSelectionMode(QAbstractItemView.NoSelection)
        sessions.add(self.list_sessions)
        sessions.add(ui.note("Es lo mismo que muestra el control de volumen de Windows. "
                             "Spotify, YouTube en el navegador, YouTube Music y otros reproductores."))
        return sessions

    def _np_log_panel(self):
        self.list_log = ui.log_list(110)
        log = ui.Panel("Actividad", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)
        return log

    def _np_when_panel(self, cfg):
        when = ui.Panel("Cuándo aparece")
        form = ui.FormGrid()
        self.cb_enabled = QCheckBox("Detectar lo que suena y mostrarlo en OBS")
        self.cb_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_enabled.toggled.connect(self._set_enabled)
        form.add_full(self.cb_enabled)
        form.add_spacing(2)
        seg = ui.Segmented([("always", "Fijo"), ("change", "Al cambiar de tema"), ("command", "Solo con comando")],
                           cfg.get("mode", "change"))
        spin = QSpinBox()
        spin.setRange(3, 120)
        spin.setSuffix(" s")
        spin.setValue(int(cfg.get("seconds", 10)))
        spin.setEnabled(cfg.get("mode") != "always")
        spin.valueChanged.connect(lambda v: (cfg.__setitem__("seconds", v), self._save(False)))

        def set_mode(mode):
            cfg["mode"] = mode
            spin.setEnabled(mode != "always")
            self._save()
            if mode == "always":
                self.np.show()
            else:
                self.np.hide()

        seg.changed.connect(set_mode)
        form.add_row("Modo", seg)
        form.add_row("Se ve durante", spin)
        inp_cmd = QLineEdit(cfg.get("commands", ""))
        inp_cmd.setPlaceholderText("!cancion, !song")
        inp_cmd.editingFinished.connect(lambda: (cfg.__setitem__("commands", inp_cmd.text().strip()), self._save(False)))
        form.add_row("Comandos del chat", inp_cmd)
        sp_cd = QSpinBox()
        sp_cd.setRange(0, 600)
        sp_cd.setSuffix(" s")
        sp_cd.setSpecialValueText("Sin cooldown")
        sp_cd.setValue(int(cfg.get("cooldown", 15)))
        sp_cd.valueChanged.connect(lambda v: (cfg.__setitem__("cooldown", v), self._save(False)))
        form.add_row("Cooldown", sp_cd)
        when.add(form)
        when.add(ui.note("Los comandos muestran el overlay en cualquier modo; los mods no tienen cooldown."))
        return when

    def _np_sources_panel(self, cfg):
        src = ui.Panel("Qué se muestra")
        form = ui.FormGrid()
        sources = cfg.setdefault("sources", {})
        checks = [self._check(name, key, parent=sources)
                  for key, name in (("spotify", "Spotify"), ("browser", "Navegador"), ("other", "Otros"))]
        form.add_row("Reproductores", ui.inline(*checks, spacing=14))
        form.add_full(self._check("Ignorar lo que no tiene artista (directos de Kick o Twitch)", "skip_no_artist"))
        form.add_full(self._check("Mostrar el video de VideoShare mientras se reproduce", "videoshare"))
        src.add(form)
        return src

    def _np_look_panel(self, cfg):
        look = ui.Panel("Diseño")
        form = ui.FormGrid()
        seg_style = ui.Segmented([("paper", "Papel"), ("lacquer", "Laca")], cfg.get("style", "paper"))
        seg_style.changed.connect(lambda v: (cfg.__setitem__("style", v), self._save()))
        form.add_row("Estilo", seg_style)
        cmb_pos = QComboBox()
        for value, text in POSITIONS:
            cmb_pos.addItem(text, value)
        cmb_pos.setCurrentIndex(max(0, cmb_pos.findData(cfg.get("position", "bottom-left"))))
        cmb_pos.currentIndexChanged.connect(lambda _: (cfg.__setitem__("position", cmb_pos.currentData()),
                                                      self._save()))
        form.add_row("Posición", cmb_pos)
        form.add_full(self._check("Mostrar la portada", "show_cover"))
        form.add_full(self._check("Mostrar la barra de progreso", "show_progress"))
        look.add(form)
        return look

    def _np_obs_panel(self):
        obs = ui.Panel("Link para OBS")
        obs.add(self.hub.obs_link("nowplaying"))
        obs.add(ui.note("Fuente de navegador de pantalla completa (1920×1080)."))
        return obs

    def _set_enabled(self, value):
        self.np.set_enabled(value)
        self._save(False)
        self.hub.refresh_tool_states()
        self._show_track(self.np.track)

    def sync_enabled(self):
        if hasattr(self, "cb_enabled"):
            self.cb_enabled.blockSignals(True)
            self.cb_enabled.setChecked(self.np.enabled)
            self.cb_enabled.blockSignals(False)

    def _show_now(self):
        if not self.hub.socket_connected():
            ui.set_status_text(self.lbl_show, "warn", "El servidor no está conectado.")
        elif self.np.show():
            ui.set_status_text(self.lbl_show, "ok", "Mostrando en OBS.")
        else:
            ui.set_status_text(self.lbl_show, "warn", "No suena nada que se pueda mostrar.")

    def _on_visible(self, visible):
        if hasattr(self, "lbl_visible"):
            if not self.np.track:
                ui.set_status_text(self.lbl_visible, "idle", "")
            elif visible or self.cfg.get("mode") == "always":
                ui.set_status_text(self.lbl_visible, "ok", "Visible en OBS")
            else:
                ui.set_status_text(self.lbl_visible, "idle", "Oculto en OBS")

    def _show_track(self, track):
        if not hasattr(self, "lbl_title"):
            return
        if not self.np.enabled:
            self.lbl_app.setText("")
            self.lbl_title.setText("Detección apagada")
            self.lbl_artist.setText("")
            self._set_cover(None)
        elif not track:
            self.lbl_app.setText("")
            self.lbl_title.setText("No suena nada")
            self.lbl_artist.setText("Reproducí algo en Spotify o en el navegador.")
            self._set_cover(None)
        else:
            self.lbl_app.setText(track["app"].upper())
            self.lbl_title.setText(track["title"])
            self.lbl_artist.setText(track["artist"])
            self._set_cover(track)
        self._on_visible(self.np.visible)

    def _set_cover(self, track):
        key = track["key"] if track else None
        if key == self._cover_key and track and track.get("thumb"):
            return
        self._cover_key = key
        thumb = (track or {}).get("thumb", "")
        if thumb.startswith("data:image"):
            pix = QPixmap()
            pix.loadFromData(base64.b64decode(thumb.split(",", 1)[1]))
            self._apply_cover(pix)
        elif thumb.startswith("https://"):
            reply = self.net.get(QNetworkRequest(QUrl(thumb)))
            reply.finished.connect(lambda r=reply, k=key: self._cover_loaded(r, k))
            self._apply_cover(None)
        else:
            self._apply_cover(None)

    def _cover_loaded(self, reply, key):
        pix = QPixmap()
        pix.loadFromData(bytes(reply.readAll()))
        reply.deleteLater()
        if key == self._cover_key:
            self._apply_cover(pix)

    def _apply_cover(self, pix):
        if pix is None or pix.isNull():
            self.lbl_cover.setPixmap(QPixmap())
            self.lbl_cover.setText("M")
            return
        self.lbl_cover.setText("")
        self.lbl_cover.setPixmap(pix.scaled(COVER, COVER, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
                                 .copy(0, 0, COVER, COVER))

    def _fill_sessions(self, sessions):
        if not hasattr(self, "list_sessions"):
            return
        self.list_sessions.clear()
        if not self.np.enabled:
            self.list_sessions.addItem("La detección está apagada.")
            return
        if not sessions:
            self.list_sessions.addItem("No hay nada reproduciéndose en Windows.")
            return
        chosen = pick_session(sessions, self.cfg)
        for s in sessions:
            status = STATUS_NAMES.get(s.get("status"), s.get("status", "").lower())
            text = f"{app_name(s.get('app', ''))} — {s.get('title') or 'sin título'}"
            if s.get("artist"):
                text += f" · {s['artist']}"
            text += f"  ({status})"
            mark = "○ " if chosen is s else "   "
            self.list_sessions.addItem(mark + text)
        # Si cambiaron los datos de la sesión mostrada (por ejemplo, llegó la portada)
        if self.np.track and self._cover_key == self.np.track.get("key") and not self.lbl_cover.pixmap().isNull():
            return
        self._show_track(self.np.track)

    def _log(self, line, ok=True):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, f"[{datetime.now():%H:%M:%S}] {line}", limit=300)

    # ------------------------------------------------------------------
    # Vista previa (panel lateral) y ayuda
    # ------------------------------------------------------------------
    def create_preview_page(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Vista previa del overlay. Usá «Mostrar ahora» en el Panel.", "muted", wrap=True))
        self.view = self.hub.make_preview_view()
        self.hub.register_preview(self.view, "nowplaying")
        lay.addWidget(self.hub.preview_frame(self.view), 1)
        return body

    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.steps([
            "Reproducí música en Spotify, YouTube (en el navegador), YouTube Music u otro reproductor.",
            "La app lo detecta sola: no hace falta iniciar sesión ni conectar cuentas.",
            "En OBS: agregá una *Fuente de navegador* de pantalla completa con el link del **Panel**.",
        ])
        doc.heading("Cuándo aparece")
        doc.bullets([
            "**Fijo**: queda en pantalla mientras suena algo.",
            "**Al cambiar de tema**: aparece unos segundos con cada tema nuevo.",
            "**Solo con comando**: aparece cuando alguien escribe `!cancion` (o los comandos que elijas).",
            "Con **VideoShare** reproduciendo, se muestra el video pedido y quién lo pidió.",
        ])
        doc.note("Si hay varias cosas sonando, se muestra la que Windows tiene como actual; "
                 "si no, Spotify antes que el navegador.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
