"""Personajes IA → Personajes: lista, personalidad, voz y apariencia (PNG o Live2D)."""
from __future__ import annotations

import copy
import threading

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QFileDialog,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMessageBox,
    QPlainTextEdit,
    QSpinBox,
    QWidget,
)

import aichar
import ui_kit as ui
from hub_server import tool_url
from tts import short_voice_name
from aichar_common_ui import (  # noqa: F401
    PLATFORMS,
    PERMISSIONS,
    MIC_MODES,
    WHISPER_MODELS,
    LANGUAGES,
    POSITIONS,
    PHASES,
    MIC_STATES,
    narrow,
    swap,
    LevelMeter,
)


class AiCharCharactersMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Personajes
    # ------------------------------------------------------------------
    def create_characters_page(self):
        body, lay = ui.page_body()
        roster = self._chars_roster_panel()
        who = self._chars_who_panel()
        mind = self._chars_mind_panel()
        voice = self._chars_voice_panel()
        look = self._chars_look_panel()

        self.editor = [who, mind, voice, look]
        lay.addLayout(ui.columns([roster], [who], stretches=[2, 3]))
        lay.addLayout(ui.columns([mind, voice], [look], stretches=[2, 3]))   # mismo reparto que la fila de arriba
        self._fill_voices()
        self._fill_chars()
        return body

    def _chars_roster_panel(self):
        roster = ui.Panel("Personajes", grow=True)
        self.list_chars = QListWidget()
        self.list_chars.setMinimumHeight(260)
        self.list_chars.currentItemChanged.connect(lambda item, _prev: self._select(item.data(Qt.UserRole)
                                                                                     if item else None))
        roster.add(self.list_chars, 1)
        roster.add(ui.button_row(
            ui.button("Nuevo", "primary", on_click=self._new_char),
            ui.button("Duplicar", on_click=self._dup_char),
            ui.button("Borrar", "danger", on_click=self._del_char),
        ))
        roster.add(ui.note("Los marcados con ○ están en escena: aparecen en OBS y contestan."))
        return roster

    def _chars_who_panel(self):
        who = ui.Panel("Personaje")
        form = ui.FormGrid()
        self.inp_name = QLineEdit()
        self.inp_name.editingFinished.connect(lambda: self._set("name", self.inp_name.text().strip() or "Sin nombre"))
        form.add_row("Nombre", self.inp_name)
        self.inp_aliases = QLineEdit()
        self.inp_aliases.setPlaceholderText("apodos separados por coma")
        self.inp_aliases.editingFinished.connect(lambda: self._set("aliases", self.inp_aliases.text().strip()))
        form.add_row("Apodos", self.inp_aliases, hint="Si el chat lo nombra, contesta (si está activado en IA y chat).")
        self.inp_command = QLineEdit()
        self.inp_command.setPlaceholderText("!pato")
        self.inp_command.editingFinished.connect(lambda: self._set("command", self.inp_command.text().strip().lower()))
        form.add_row("Comando", self.inp_command)
        self.cb_active = QCheckBox("En escena")
        self.cb_active.toggled.connect(lambda v: self._set("active", v, resend=True))
        self.cb_main = QCheckBox("Principal (micrófono, comando general y alertas)")
        self.cb_main.toggled.connect(self._set_main)
        form.add_full(self.cb_active)
        form.add_full(self.cb_main)
        who.add(form)
        return who

    def _chars_mind_panel(self):
        mind = ui.Panel("Personalidad")
        self.txt_personality = QPlainTextEdit()
        self.txt_personality.setPlaceholderText("Quién es, cómo habla, qué le gusta, qué odia, sus muletillas…")
        self.txt_personality.setMinimumHeight(130)
        self.txt_personality.textChanged.connect(
            lambda: self._set("personality", self.txt_personality.toPlainText(), quiet=True))
        mind.add(self.txt_personality)
        mind.add(ui.note("Cuanto más concreta, mejor: «habla como un pirata viejo, odia a las gaviotas "
                         "y exagera todo» funciona mejor que «gracioso»."))
        return mind

    def _chars_voice_panel(self):
        voice = ui.Panel("Voz")
        form = ui.FormGrid()
        self.cmb_voice = narrow(QComboBox())
        self.cmb_voice.currentIndexChanged.connect(lambda _: self._set("voice", self.cmb_voice.currentData() or ""))
        form.add_row("Voz", self.cmb_voice)
        self.sp_volume = QSpinBox()
        self.sp_volume.setRange(0, 100)
        self.sp_volume.setSuffix(" %")
        self.sp_volume.valueChanged.connect(lambda v: self._set("volume", v))
        self.sp_rate = QSpinBox()
        self.sp_rate.setRange(-10, 10)
        self.sp_rate.valueChanged.connect(lambda v: self._set("rate", v))
        form.add_row("Volumen", self.sp_volume)
        form.add_row("Velocidad", self.sp_rate, hint="De -10 (lenta) a 10 (rápida).")
        voice.add(form)
        voice.add(ui.button_row(ui.button("Probar voz", on_click=self._test_voice)))
        voice.add(ui.note("Son las voces de Texto a voz (de Windows, neuronales o en línea). Se escucha por "
                          "el overlay de OBS o por la salida elegida en IA y chat (y en la «Vista previa» "
                          "con el sonido activado)."))
        return voice

    def _chars_look_panel(self):
        look = ui.Panel("Apariencia")
        self.seg_kind = ui.Segmented([("png", "Imagen PNG"), ("live2d", "Live2D")], "png")
        self.seg_kind.changed.connect(self._set_kind)
        look.add(self.seg_kind)
        png, l2d = self._png_editor(), self._live2d_editor()
        look.add(png)
        look.add(l2d)
        self.show_kind = swap(png, l2d)
        self.show_kind(0)
        look.add(ui.hrule())
        form = ui.FormGrid()
        self.seg_pos = ui.Segmented(POSITIONS, "right")
        self.seg_pos.changed.connect(lambda v: self._set("position", v, resend=True))
        form.add_row("Posición", self.seg_pos)
        self.sp_height = QSpinBox()
        self.sp_height.setRange(120, 1080)
        self.sp_height.setSingleStep(20)
        self.sp_height.setSuffix(" px")
        self.sp_height.valueChanged.connect(lambda v: self._set("height", v, resend=True))
        self.sp_bounce = QSpinBox()
        self.sp_bounce.setRange(0, 300)
        self.sp_bounce.setSuffix(" %")
        self.sp_bounce.valueChanged.connect(lambda v: self._set("bounce", v, resend=True))
        form.add_row("Alto", self.sp_height, hint="En una pantalla de 1080 de alto.")
        form.add_row("Rebote", self.sp_bounce, hint="Cuánto salta al hablar (0 = quieto).")
        self.cb_mirror = QCheckBox("Espejar (mirar para el otro lado)")
        self.cb_mirror.toggled.connect(lambda v: self._set("mirror", v, resend=True))
        form.add_full(self.cb_mirror)
        look.add(form)
        self.link_char = ui.CopyField("")
        look.add(ui.field_label("Link para OBS solo de este personaje"))
        look.add(self.link_char)
        return look

    def _png_editor(self):
        w = QWidget()
        form = ui.FormGrid()
        w.setLayout(form)
        self.png_fields = {}
        for key, text, hint in (("idle", "Boca cerrada", "La imagen de siempre (PNG con fondo transparente)."),
                                ("talk", "Boca abierta", "Opcional: se alterna con la otra mientras habla.")):
            field = QLineEdit()
            field.setReadOnly(True)
            field.setPlaceholderText("Sin imagen")
            self.png_fields[key] = field
            row = ui.inline(field, ui.button("Elegir…", on_click=lambda _=False, k=key: self._pick_image(k)),
                            ui.button("Quitar", "ghost", on_click=lambda _=False, k=key: self._clear_image(k)),
                            spacing=6, stretch_end=False)
            form.add_row(text, row, hint=hint)
        form.add_spacing(4)
        form.add_full(ui.field_label("Expresiones"))
        self.list_expr = QListWidget()
        self.list_expr.setFixedHeight(92)
        form.add_full(self.list_expr)
        self.inp_expr = QLineEdit()
        self.inp_expr.setPlaceholderText("nombre, por ejemplo: enojado")
        form.add_full(ui.inline(self.inp_expr, ui.button("Agregar con imagen…", on_click=self._add_expression),
                                spacing=6, stretch_end=False))
        form.add_full(ui.button_row(
            ui.button("Boca abierta de la elegida…", on_click=self._expression_talk),
            ui.button("Quitar", "ghost", on_click=self._del_expression)))
        form.add_full(ui.note("La IA elige la expresión según lo que dice. Sin imagen propia de boca abierta, "
                              "la expresión solo rebota."))
        return w

    def _live2d_editor(self):
        w = QWidget()
        form = ui.FormGrid()
        w.setLayout(form)
        self.inp_model = QLineEdit()
        self.inp_model.setReadOnly(True)
        self.inp_model.setPlaceholderText("Sin modelo")
        form.add_row("Modelo", ui.inline(self.inp_model, ui.button("Elegir .model3.json…", on_click=self._pick_model),
                                         spacing=6, stretch_end=False))
        self.inp_mouth = QLineEdit()
        self.inp_mouth.editingFinished.connect(self._set_mouth)
        form.add_row("Parámetro de la boca", self.inp_mouth, hint="Casi siempre ParamMouthOpenY.")
        self.lbl_l2d_expr = ui.label("", "muted", wrap=True)
        form.add_row("Expresiones", self.lbl_l2d_expr)
        self.lbl_core = ui.status_text()
        self.btn_core = ui.button("Bajar el motor de Live2D", on_click=self._download_core)
        form.add_row("Motor", ui.inline(self.btn_core, self.lbl_core, spacing=8))
        form.add_full(ui.note("Modelos de Cubism 3 o 4 (los de VTube Studio). Se copian solo los archivos que "
                              "usa el modelo. El motor de Live2D (Cubism Core) es de Live2D Inc. y tiene su propia "
                              "licencia: se baja una sola vez desde su sitio y queda en tu PC. Al bajarlo aceptás "
                              f"su licencia ({aichar.CUBISM_LICENSE_URL})."))
        self._show_core()
        return w

    def _show_core(self):
        if aichar.has_cubism_core():
            ui.set_status_text(self.lbl_core, "ok", "Instalado")
            self.btn_core.setText("Volver a bajar")
        else:
            ui.set_status_text(self.lbl_core, "warn", "Falta: sin él los modelos Live2D no se ven")

    def _download_core(self):
        self.btn_core.setEnabled(False)
        ui.set_status_text(self.lbl_core, "idle", "Bajando…")

        def run():
            try:
                aichar.download_cubism_core()
                self._core_done.emit("")
            except ValueError as e:
                self._core_done.emit(str(e))
        threading.Thread(target=run, daemon=True, name="cubism-core").start()

    def _on_core_done(self, error):
        self.btn_core.setEnabled(True)
        if error:
            ui.set_status_text(self.lbl_core, "error", error)
            return
        self._show_core()
        self._log("○ Motor de Live2D instalado")
        self.engine.send_state()   # que el overlay vuelva a intentar cargar los modelos

    # --- lista de personajes ---
    def _fill_chars(self, select=None):
        if not hasattr(self, "list_chars"):
            return
        select = select or self.current_id
        self.list_chars.blockSignals(True)
        self.list_chars.clear()
        main = self.engine.main()
        for c in self.engine.characters:
            mark = "○" if c.get("active") else " "
            star = "  · principal" if main is not None and c is main else ""
            item = QListWidgetItem(f"{mark} {c.get('name') or '(sin nombre)'}{star}")
            item.setData(Qt.UserRole, c["id"])
            self.list_chars.addItem(item)
        self.list_chars.blockSignals(False)
        ids = [c["id"] for c in self.engine.characters]
        if select not in ids:
            select = ids[0] if ids else None
        if select:
            self.list_chars.setCurrentRow(ids.index(select))
        self._select(select)
        self._fill_talk_chars()

    def _char(self):
        return self.engine.find(self.current_id)

    def _select(self, char_id):
        self.current_id = char_id
        char = self._char()
        if not hasattr(self, "editor"):
            return
        for panel in self.editor:
            panel.setEnabled(char is not None)
        if char is None:
            return
        self._loading = True
        self.inp_name.setText(char.get("name", ""))
        self.inp_aliases.setText(char.get("aliases", ""))
        self.inp_command.setText(char.get("command", ""))
        self.cb_active.setChecked(bool(char.get("active")))
        main = self.engine.main()
        self.cb_main.setChecked(main is char)
        self.txt_personality.setPlainText(char.get("personality", ""))
        self._fill_voices()
        self.sp_volume.setValue(int(char.get("volume", 100)))
        self.sp_rate.setValue(int(char.get("rate", 0)))
        kind = char.get("kind", "png")
        self.seg_kind.set_current(kind)
        self.show_kind(1 if kind == "live2d" else 0)
        images = char.setdefault("images", {"idle": "", "talk": ""})
        for key, field in self.png_fields.items():
            field.setText(images.get(key, ""))
        self._fill_expressions()
        l2d = char.setdefault("live2d", {"model": "", "mouth": "ParamMouthOpenY", "expressions": []})
        self.inp_model.setText(l2d.get("model", ""))
        self.inp_mouth.setText(l2d.get("mouth") or "ParamMouthOpenY")
        exps = l2d.get("expressions") or []
        self.lbl_l2d_expr.setText(", ".join(exps) if exps else "El modelo no trae expresiones.")
        self.seg_pos.set_current(char.get("position", "right"))
        self.sp_height.setValue(int(char.get("height", 480)))
        self.sp_bounce.setValue(int(char.get("bounce", 100)))
        self.cb_mirror.setChecked(bool(char.get("mirror")))
        self.link_char.setText(tool_url("aichar", f"/?char={char['id']}"))
        self._loading = False

    def _set(self, key, value, resend=False, quiet=False):
        char = self._char()
        if self._loading or char is None or char.get(key) == value:
            return
        char[key] = value
        self._save(resend or key in ("name", "active"))
        if key in ("name", "active") and not quiet:
            self._fill_chars()

    def _set_main(self, value):
        char = self._char()
        if self._loading or char is None:
            return
        if value:
            self.cfg["main"] = char["id"]
        elif self.cfg.get("main") == char["id"]:
            self.cfg["main"] = ""
        self._save()
        self._fill_chars()

    def _new_char(self):
        char = aichar.new_character()
        self.engine.characters.append(char)
        self._save(resend=True)
        self._fill_chars(char["id"])
        self.inp_name.setFocus()
        self.inp_name.selectAll()

    def _dup_char(self):
        char = self._char()
        if char is None:
            return
        twin = copy.deepcopy(char)
        twin["id"] = aichar.new_character()["id"]
        twin["name"] = f"{char.get('name', '')} (copia)"
        twin["command"] = ""
        # Las imágenes siguen apuntando a la carpeta del original: se copian aparte para poder borrarlo
        twin["images"] = {"idle": "", "talk": ""}
        twin["expressions"] = []
        twin["live2d"] = {"model": "", "mouth": char.get("live2d", {}).get("mouth", "ParamMouthOpenY"),
                          "expressions": []}
        self.engine.characters.append(twin)
        self._save(resend=True)
        self._fill_chars(twin["id"])

    def _del_char(self):
        char = self._char()
        if char is None:
            return
        answer = QMessageBox.question(self.hub, "Borrar personaje",
                                      f"¿Borrar a {char.get('name')}? Se borran también sus imágenes copiadas "
                                      "(los archivos originales quedan donde estaban).")
        if answer != QMessageBox.Yes:
            return
        self.engine.characters.remove(char)
        self.engine.forget(char["id"])
        aichar.remove_files(char["id"])
        if self.cfg.get("main") == char["id"]:
            self.cfg["main"] = ""
        self.current_id = None
        self._save(resend=True)
        self._fill_chars()

    # --- voz ---
    def _fill_voices(self):
        if not hasattr(self, "cmb_voice"):
            return
        char = self._char()
        current = (char or {}).get("voice", "")
        self.cmb_voice.blockSignals(True)
        self.cmb_voice.clear()
        self.cmb_voice.addItem("La predeterminada del TTS", "")
        for v in self.hub.tts_engine.voice_list():
            self.cmb_voice.addItem(short_voice_name(v["name"]) + f"  ·  {v['name']}", v["name"])
        idx = self.cmb_voice.findData(current)
        if idx < 0 and current:
            self.cmb_voice.addItem(f"{current} (no está instalada)", current)
            idx = self.cmb_voice.count() - 1
        self.cmb_voice.setCurrentIndex(max(0, idx))
        self.cmb_voice.blockSignals(False)

    def _test_voice(self):
        char = self._char()
        if char is not None:
            self.engine.ask(char, "Prueba", f"Hola, soy {char.get('name', 'yo')}. ¿Se me escucha bien?",
                            source="panel", direct=True)

    # --- apariencia ---
    def _set_kind(self, kind):
        self.show_kind(1 if kind == "live2d" else 0)
        self._set("kind", kind, resend=True)

    def _pick_file(self, title, pattern):
        path, _ = QFileDialog.getOpenFileName(self.hub, title, "", pattern)
        return path

    def _pick_image(self, key):
        char = self._char()
        path = self._pick_file("Elegir imagen", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path or char is None:
            return
        try:
            value = aichar.copy_image(char["id"], path, key)
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        char.setdefault("images", {})[key] = value
        self.png_fields[key].setText(value)
        self._save(resend=True)
        self._warn_opaque(path)

    def _warn_opaque(self, path):
        if not aichar.has_transparency(path):
            QMessageBox.information(
                self.hub, "Imagen sin fondo transparente",
                "Esta imagen no tiene partes transparentes, así que en OBS se va a ver con su fondo "
                "(un recuadro blanco o del color que traiga).\n\nUsá un PNG con fondo transparente. Si "
                "lo bajaste de internet, muchas veces el «fondo a cuadritos» está pintado: pasalo por un "
                "quitafondos (remove.bg, Photoshop, etc.) y volvé a cargarlo.")

    def _clear_image(self, key):
        char = self._char()
        if char is not None:
            char.setdefault("images", {})[key] = ""
            self.png_fields[key].setText("")
            self._save(resend=True)

    def _fill_expressions(self):
        self.list_expr.clear()
        for e in (self._char() or {}).get("expressions", []):
            talk = " + boca abierta" if e.get("talk") else ""
            self.list_expr.addItem(f"{e.get('name')}{talk}")

    def _add_expression(self):
        char = self._char()
        name = self.inp_expr.text().strip().lower()
        if char is None:
            return
        if not name:
            QMessageBox.information(self.hub, "Expresión", "Primero escribí el nombre de la expresión.")
            return
        path = self._pick_file(f"Imagen de «{name}»", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path:
            return
        try:
            value = aichar.copy_image(char["id"], path, f"exp_{name}")
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        self._warn_opaque(path)
        exps = char.setdefault("expressions", [])
        found = next((e for e in exps if e.get("name") == name), None)
        if found:
            found["idle"] = value
        else:
            exps.append({"name": name, "idle": value, "talk": ""})
        self.inp_expr.clear()
        self._fill_expressions()
        self._save(resend=True)

    def _expression_talk(self):
        char = self._char()
        row = self.list_expr.currentRow()
        if char is None or row < 0:
            QMessageBox.information(self.hub, "Expresión", "Elegí una expresión de la lista.")
            return
        exp = char["expressions"][row]
        path = self._pick_file(f"Boca abierta de «{exp['name']}»", "Imágenes (*.png *.gif *.webp *.jpg *.jpeg)")
        if not path:
            return
        try:
            exp["talk"] = aichar.copy_image(char["id"], path, f"exp_{exp['name']}_talk")
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Imagen", str(e))
            return
        self._warn_opaque(path)
        self._fill_expressions()
        self._save(resend=True)

    def _del_expression(self):
        char = self._char()
        row = self.list_expr.currentRow()
        if char is not None and row >= 0:
            del char["expressions"][row]
            self._fill_expressions()
            self._save(resend=True)

    def _pick_model(self):
        char = self._char()
        path = self._pick_file("Elegir modelo Live2D", "Modelo Live2D (*.model3.json)")
        if not path or char is None:
            return
        try:
            model, exps = aichar.copy_live2d(char["id"], path)
        except (OSError, ValueError) as e:
            QMessageBox.warning(self.hub, "Live2D", str(e))
            return
        l2d = char.setdefault("live2d", {})
        l2d["model"] = model
        l2d["expressions"] = exps
        self._save(resend=True)
        self._select(char["id"])

    def _set_mouth(self):
        char = self._char()
        if char is not None and not self._loading:
            char.setdefault("live2d", {})["mouth"] = self.inp_mouth.text().strip() or "ParamMouthOpenY"
            self._save(resend=True)
