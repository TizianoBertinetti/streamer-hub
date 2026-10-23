"""Personajes IA: vista previa y ayuda."""
from __future__ import annotations


from PySide6.QtWidgets import (
    QCheckBox,
)

import ui_kit as ui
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


class AiCharInfoMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Vista previa (al costado) y ayuda
    # ------------------------------------------------------------------
    def create_preview_page(self):
        body, lay = ui.page_body(scroll=False)
        self.cb_preview_sound = QCheckBox("Con sonido")
        self.cb_preview_sound.setToolTip("Apagalo si también tenés OBS abierto: se escucharía doble.")
        lay.addWidget(self.cb_preview_sound)
        self.view = self.hub.make_preview_view(autoplay=True)
        self.preview_entry = self.hub.register_preview(self.view, "aichar")
        # register_preview agrega "?preview=1" al final: el "&_=" lo deja como valor de relleno
        self.cb_preview_sound.toggled.connect(
            lambda v: self.hub.change_preview(self.preview_entry, "/?preview=1&sound=1&_=" if v else "/"))
        lay.addWidget(self.hub.preview_frame(self.view), 1)
        return body

    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa")
        doc.steps([
            "En **IA y chat**, elegí Gemini u OpenAI, pegá tu clave y tocá **Probar conexión**.",
            "En **Personajes**, armá el tuyo: nombre, comando, personalidad, voz y apariencia (PNG o Live2D).",
            "En OBS: agregá una *Fuente de navegador* de pantalla completa con el **Link para OBS** del **Panel** "
            "y activá "
            "«Controlar el audio desde OBS».",
            "Probá desde el **Panel** con «Hablale». Después, el chat le habla con su comando o nombrándolo.",
        ])
        doc.heading("Qué escucha")
        doc.bullets([
            "**Chat**: el comando del personaje (`!pato hola`), el comando general (`!ia`, al principal), "
            "nombrarlo, o un mensaje al azar cada tanto.",
            "**Escuchar el chat**: cada tantos segundos (lo elegís en IA y chat) el principal lee todo lo que "
            "se escribió en ese rato y lo comenta, aunque nadie lo nombre.",
            "**Micrófono**: *pulsar para hablar* (botón o tecla del Control Deck) o *siempre escuchando* "
            "(contesta si nombrás a un personaje). Se pasa a texto en tu compu con faster-whisper.",
            "**Alertas**: el principal puede comentar subs, regalos, donaciones y raids.",
        ])
        doc.heading("Apariencia")
        doc.bullets([
            "**PNG**: una imagen quieta y, si querés, otra con la boca abierta; rebota con el volumen de la voz. "
            "Con **expresiones** (enojado, feliz…) la IA elige la cara según lo que dice.",
            "**Live2D**: elegí el `.model3.json`; la boca se mueve con la voz y la IA usa las expresiones del modelo.",
            "Cada personaje tiene su link propio (`?char=`) para ubicarlo donde quieras en OBS. No uses ese link "
            "y el general a la vez para el mismo personaje: hablaría dos veces.",
            "Con «Mostrar a los personajes solo mientras hablan» aparecen con la voz y se van con el globo "
            "(en la vista previa quedan tenues para poder ubicarlos).",
        ])
        doc.heading("Por dónde suena")
        doc.bullets([
            "Normalmente la voz sale por la fuente de navegador de OBS.",
            "En **IA y chat → Salida del audio** podés elegir una salida de Windows (otros auriculares, un "
            "cable virtual): la voz suena desde la app y el overlay solo mueve la boca. Para que se escuche en "
            "el stream, capturá esa salida en OBS.",
        ])
        doc.note("Uno habla por vez: lo demás espera en la cola. «Callar» corta al que está hablando y el "
                 "Control Deck tiene acciones para callar, encender o apagar y pulsar para hablar.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def _log(self, line):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line if line.startswith("[") else f"· {line}", limit=300)
