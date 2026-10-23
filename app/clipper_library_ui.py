"""Clipper → Clips: la biblioteca, exportar varios y subir."""
from __future__ import annotations

import os
import time

from PySide6.QtCore import QSize, Qt, QUrl, Slot
from PySide6.QtGui import QDesktopServices, QIcon, QPixmap
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QComboBox, QLineEdit, QListView, QListWidget,
    QListWidgetItem, QProgressBar,
)

import clip_render as render
import clip_subs as subs
import ui_kit as ui
from clip_widgets import clock
from clipper import REASON_NAMES
from youtube_upload import video_url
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


class ClipperLibraryMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Clips (biblioteca)
    # ------------------------------------------------------------------
    def create_library_page(self):
        body, lay = ui.page_body()

        lib = ui.Panel("Clips", grow=True, actions=[
            ui.button("Abrir carpeta", "ghost", "small", on_click=lambda: open_path(self.library.folder)),
        ])
        self.cb_filter = QComboBox()
        self.cb_filter.currentIndexChanged.connect(self._fill_library)
        self.cb_order = QComboBox()
        self.cb_order.addItem("Más nuevos", "new")
        self.cb_order.addItem("Mejores", "best")
        self.cb_order.setToolTip("Mejores: los de pico de chat más fuerte primero")
        self.cb_order.currentIndexChanged.connect(self._fill_library)
        self.chk_fav = QCheckBox("Favoritos")
        self.chk_fav.toggled.connect(self._fill_library)
        self.lbl_count = ui.label("", "muted")
        lib.add(ui.inline(self.cb_filter, self.cb_order, self.chk_fav, self.lbl_count, stretch_end=True))
        self.grid = QListWidget()
        self.grid.setViewMode(QListView.IconMode)
        self.grid.setResizeMode(QListView.Adjust)
        self.grid.setMovement(QListView.Static)
        self.grid.setIconSize(THUMB)
        self.grid.setGridSize(QSize(THUMB.width() + 18, THUMB.height() + 48))
        self.grid.setWordWrap(True)
        self.grid.setUniformItemSizes(True)
        self.grid.setMinimumHeight(340)
        self.grid.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.grid.currentItemChanged.connect(lambda *_: self._show_clip())
        self.grid.itemSelectionChanged.connect(self._sync_batch)
        self.grid.itemDoubleClicked.connect(lambda *_: self._edit_selected())
        lib.add(self.grid, 1)
        self.chk_batch_upload = QCheckBox("Subir también a YouTube")
        self.chk_batch_upload.setChecked(bool((self.cfg.get("youtube") or {}).get("after_export")))
        self.chk_batch_upload.toggled.connect(lambda v: self._set_yt("after_export", bool(v)))
        self.btn_batch = ui.button("Exportar seleccionados", "primary", on_click=self._export_selected)
        self.btn_batch_cancel = ui.button("Cancelar", on_click=self.queue.cancel)
        self.btn_batch_cancel.hide()
        lib.add(ui.inline(self.btn_batch, self.btn_batch_cancel, self.chk_batch_upload))
        self.bar_batch = QProgressBar()
        self.bar_batch.setRange(0, 1000)
        self.bar_batch.setTextVisible(False)
        self.bar_batch.setFixedHeight(6)
        self.bar_batch.hide()
        lib.add(self.bar_batch)
        self.lbl_batch = ui.status_text()
        lib.add(self.lbl_batch)
        lib.add(ui.note("Ctrl o Shift + clic para elegir varios. Cada clip sale con lo que tenga editado; si "
                        "nunca lo abriste, con el formato por defecto, la cámara marcada de su canal y "
                        "subtítulos automáticos."))

        detail = ui.Panel("Detalle")
        self.lbl_clip = ui.label("Elegí un clip.", "muted", wrap=True)
        self.lbl_clip.setMinimumWidth(10)
        detail.add(self.lbl_clip)
        self.inp_title = QLineEdit()
        self.inp_title.setPlaceholderText("Nombre del clip")
        self.inp_title.editingFinished.connect(self._rename)
        self.chk_clip_fav = QCheckBox("Favorito")
        self.chk_clip_fav.toggled.connect(self._toggle_fav)
        form = ui.FormGrid()
        form.add_row("Nombre", self.inp_title)
        form.add_row("", self.chk_clip_fav)
        detail.add(form)
        self.btn_edit = ui.button("Editar", "primary", on_click=self._edit_selected)
        self.btn_play = ui.button("Ver", on_click=lambda: self.current_lib and open_path(
            self.library.file(self.current_lib)))
        self.btn_delete = ui.button("Borrar", "danger", on_click=self._delete_clip)
        detail.add(ui.button_row(self.btn_edit, self.btn_play, self.btn_delete))
        self.btn_lib_upload = ui.button("Subir a YouTube", size="small", on_click=self._upload_selected,
                                        tooltip="Sube la última exportación (si no hay, lo exporta antes)")
        self.btn_lib_youtube = ui.button("Ver en YouTube", "ghost", "small", on_click=self._open_youtube)
        detail.add(ui.button_row(self.btn_lib_upload, self.btn_lib_youtube))
        detail.add(ui.label("Chat durante el clip", "fieldLabel"))
        self.list_clip_chat = ui.log_list(170)
        detail.add(self.list_clip_chat)
        self.lbl_exports = ui.label("", "muted", wrap=True)
        detail.add(self.lbl_exports)

        lay.addLayout(ui.columns([lib], [detail], stretches=[3, 2]))
        self.current_lib = None
        self._fill_filter()
        self._fill_library()
        self._sync_batch()
        return body

    def _fill_filter(self):
        if not hasattr(self, "cb_filter"):
            return
        current = self.cb_filter.currentData()
        self.cb_filter.blockSignals(True)
        self.cb_filter.clear()
        self.cb_filter.addItem("Todos los canales", "")
        names = {}
        for c in self.library.clips:
            names.setdefault(c.get("source", ""), c.get("source_name") or c.get("source", ""))
        for sid, name in sorted(names.items(), key=lambda kv: kv[1].lower()):
            self.cb_filter.addItem(name, sid)
        self.cb_filter.setCurrentIndex(max(0, self.cb_filter.findData(current)))
        self.cb_filter.blockSignals(False)

    @staticmethod
    def clip_title(clip):
        return clip.get("title") or clip.get("name") or clip.get("id")

    def _fill_library(self):
        if not hasattr(self, "grid"):
            return
        keep = self.current_lib["id"] if self.current_lib else None
        chosen = {it.data(Qt.UserRole) for it in self.grid.selectedItems()}
        src = self.cb_filter.currentData() or ""
        favs = self.chk_fav.isChecked()
        self.grid.blockSignals(True)
        self.grid.clear()
        shown = 0
        for clip in self.library.sorted_clips(self.cb_order.currentData() or "new"):
            if (src and clip.get("source") != src) or (favs and not clip.get("favorite")):
                continue
            when = time.strftime("%d/%m %H:%M", time.localtime(clip.get("t") or clip.get("created") or 0))
            mark = "★ " if clip.get("favorite") else ""
            text = f"{mark}{clip.get('title') or clip.get('source_name', '')}\n{when} · {clip.get('duration', 0):.0f} s"
            item = QListWidgetItem(text)
            thumb = self.library.thumb(clip)
            if thumb and os.path.exists(thumb):
                item.setIcon(QIcon(QPixmap(thumb).scaled(THUMB, Qt.KeepAspectRatio, Qt.SmoothTransformation)))
            item.setData(Qt.UserRole, clip["id"])
            item.setToolTip(self.clip_title(clip))
            self.grid.addItem(item)
            if clip["id"] == keep:
                self.grid.setCurrentItem(item)
            shown += 1
        for i in range(self.grid.count()):         # la selección de varios no se pierde al refrescar
            if self.grid.item(i).data(Qt.UserRole) in chosen:
                self.grid.item(i).setSelected(True)
        self.grid.blockSignals(False)
        self._show_clip()                           # con las señales frenadas no se actualizó solo
        self._sync_batch()
        self.lbl_count.setText(f"{shown} clip(s)")

    def _selected_clip(self):
        item = self.grid.currentItem() if hasattr(self, "grid") else None
        return self.library.get(item.data(Qt.UserRole)) if item else None

    def _show_clip(self):
        clip = self._selected_clip()
        self.current_lib = clip
        for w in (self.btn_edit, self.btn_play, self.btn_delete, self.inp_title, self.chk_clip_fav,
                  self.btn_lib_upload):
            w.setEnabled(clip is not None)
        self.btn_lib_youtube.setVisible(bool(clip and clip.get("uploads")))
        self.list_clip_chat.clear()
        if not clip:
            self.lbl_clip.setText("Elegí un clip.")
            self.inp_title.clear()
            self.lbl_exports.setText("")
            return
        when = time.strftime("%d/%m/%Y %H:%M:%S", time.localtime(clip.get("t") or 0))
        why = ", ".join(REASON_NAMES.get(r, r) for r in clip.get("reasons", []))
        label = f" ({clip['label']})" if clip.get("label") else ""
        vod = ""
        if clip.get("vod"):
            at = int(clip["vod"].get("at", 0))
            vod = f"\nVOD «{clip['vod'].get('title', '')}», a las {at // 3600}:{at % 3600 // 60:02d}:{at % 60:02d}"
        self.lbl_clip.setText(f"{clip.get('source_name', '')} · {when} · {clip.get('duration', 0):.0f} s\n"
                              f"Motivo: {why}{label}{vod}")
        self.inp_title.setText(clip.get("title", ""))
        self.chk_clip_fav.blockSignals(True)
        self.chk_clip_fav.setChecked(bool(clip.get("favorite")))
        self.chk_clip_fav.blockSignals(False)
        for c in clip.get("chat", []):
            self.list_clip_chat.addItem(f"{clock(c.get('t', 0), tenths=False)}  {c.get('user')}: {c.get('text')}")
        exports = clip.get("exports") or []
        text = ("Exportado: " + ", ".join(render.LAYOUT_NAMES.get(e.get("kind"), e.get("kind")) for e in exports[:3])
                if exports else "Todavía no se exportó.")
        if clip.get("uploads"):
            text += f"\nEn YouTube: {video_url(clip['uploads'][0]['id'])}"
        self.lbl_exports.setText(text)

    def _rename(self):
        if self.current_lib:
            self.library.update(self.current_lib["id"], title=self.inp_title.text().strip())
            self._fill_library()

    def _toggle_fav(self, on):
        if self.current_lib:
            self.library.update(self.current_lib["id"], favorite=bool(on))
            self._fill_library()

    def _delete_clip(self):
        clip = self.current_lib
        if not clip:
            return
        if self.current and self.current["id"] == clip["id"]:
            self._close_editor_clip()
        self.library.remove(clip["id"])
        self.current_lib = None
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()

    def _edit_selected(self):
        clip = self.current_lib
        if not clip:
            return
        self.open_in_editor(clip["id"])
        tabs = self.hub.tool_pages["clipper"].tabs
        if tabs is not None:
            tabs.setCurrentIndex(3)

    # --- Exportar varios y subir ---
    def _checked_clips(self):
        if not hasattr(self, "grid"):
            return []
        ids = [it.data(Qt.UserRole) for it in self.grid.selectedItems()]
        return [c for c in (self.library.get(i) for i in ids) if c]

    def _sync_batch(self):
        if not hasattr(self, "btn_batch"):
            return
        n = len(self.grid.selectedItems())
        busy = self.queue.busy
        self.btn_batch.setText(f"Exportar {n} clips" if n > 1 else "Exportar seleccionado")
        self.btn_batch.setEnabled(n > 0)
        self.btn_batch_cancel.setVisible(busy)
        self.bar_batch.setVisible(busy)
        self.chk_batch_upload.setVisible(self.youtube.connected)

    def _export_selected(self):
        clips = self._checked_clips()
        if not clips:
            return
        if self.current and any(c["id"] == self.current["id"] for c in clips):
            self._save_edit()
        upload = self.youtube.connected and self.chk_batch_upload.isChecked()
        if upload and not self._rights_ok([c.get("source_name", "") for c in clips], "subir"):
            return
        self.queue.add(clips, upload=upload)
        ui.set_status_text(self.lbl_batch, "idle", "Exportando…")
        self._sync_batch()

    def _upload_selected(self):
        clip = self.current_lib
        if not clip:
            return
        if not self.youtube.connected:
            ui.set_status_text(self.lbl_batch, "warn", "Conectá tu cuenta de YouTube en Preferencias.")
            return
        if not self._rights_ok([clip.get("source_name", "")], "subir"):
            return
        has_export = any(os.path.exists(e.get("file", "")) for e in clip.get("exports") or [])
        self.queue.add([clip], upload=True, export=not has_export)
        self._sync_batch()

    def _open_youtube(self):
        clip = self.current_lib
        if clip and clip.get("uploads"):
            QDesktopServices.openUrl(QUrl(video_url(clip["uploads"][0]["id"])))

    @Slot(str, str, float)
    def _on_q_progress(self, cid, text, frac):
        n, total = self.queue.position()
        clip = self.library.get(cid)
        name = self.clip_title(clip) if clip else cid
        if hasattr(self, "bar_batch"):
            self.bar_batch.show()
            self.btn_batch_cancel.show()
            self.bar_batch.setValue(int(((n - 1) + frac) / max(1, total) * 1000))
            ui.set_status_text(self.lbl_batch, "idle", f"{n} de {total} · {name}: {text}")
        if self.current and self.current["id"] == cid and hasattr(self, "bar_export"):
            self.bar_export.show()
            self.bar_export.setValue(int(frac * 100))
            ui.set_status_text(self.lbl_export, "idle", text)
            self.btn_export.setEnabled(False)
            self.btn_upload.setEnabled(False)

    @Slot(str, object)
    def _on_q_transcribed(self, cid, words):
        clip = self.library.get(cid)
        if not clip:
            return
        edit = dict(clip.get("edit") or {})
        edit["words"] = words
        self.library.update(cid, edit=edit)
        if self.current and self.current["id"] == cid:
            self._loading = True
            self.txt_subs.setPlainText(subs.groups_text(subs.group_words(words)))
            self._loading = False
            self._subs_text_dirty = False
            self._sync_view()
            ui.set_status_text(self.lbl_subs, "ok" if words else "warn",
                               f"{len(words)} palabras." if words else "No se escuchó a nadie hablar.")

    @Slot(str, str, str)
    def _on_q_exported(self, cid, dest, layout):
        self.library.add_export(cid, dest, layout)
        size = os.path.getsize(dest) / 1e6 if os.path.exists(dest) else 0
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "ok", f"Listo: {os.path.basename(dest)} ({size:.1f} MB).")
        self._fill_library()

    @Slot(str, str, str)
    def _on_q_uploaded(self, cid, path, video_id):
        self.library.add_upload(cid, path, video_id)
        clip = self.library.get(cid)
        self._log(f"○ Subido a YouTube: {self.clip_title(clip) if clip else cid} — {video_url(video_id)}")
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "ok", f"Subido: {video_url(video_id)}")
        self._fill_library()

    @Slot(str, str)
    def _on_q_failed(self, cid, why):
        clip = self.library.get(cid)
        self._log(f"× {self.clip_title(clip) if clip else cid}: {why}")
        if self.current and self.current["id"] == cid and hasattr(self, "lbl_export"):
            ui.set_status_text(self.lbl_export, "error", why)
        self._last_error = why

    @Slot(int, int)
    def _on_q_idle(self, done, errors):
        if hasattr(self, "bar_batch"):
            self.bar_batch.hide()
            if errors:
                state = "warn" if errors < done else "error"
                last = getattr(self, "_last_error", "")
                ui.set_status_text(self.lbl_batch, state, f"Listo: {done - errors} de {done}. Último error: {last}")
            elif done:
                ui.set_status_text(self.lbl_batch, "ok", f"Listo: {done} clip(s). Están en la carpeta exportados."
                                   if done > 1 else "Listo. Está en la carpeta exportados.")
        if hasattr(self, "bar_export"):
            self.bar_export.hide()
            self.btn_export.setEnabled(self.current is not None)
            self.btn_upload.setEnabled(self.current is not None)
        self._sync_batch()


    def _on_clip_ready(self, _entry):
        self._fill_filter()
        self._fill_library()
        self._fill_editor_combo()
