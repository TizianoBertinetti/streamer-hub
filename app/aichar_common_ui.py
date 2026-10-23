"""Lo que comparten las pestañas de Personajes IA: opciones, ayudas de combos y el vúmetro."""
from __future__ import annotations


from PySide6.QtCore import QRectF, QSize
from PySide6.QtGui import QPainter
from PySide6.QtWidgets import (
    QComboBox,
    QSizePolicy,
    QWidget,
)

from ui_theme import theme


PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))
PERMISSIONS = (("all", "Todos"), ("subs", "Subs, VIPs y mods"), ("mods", "Solo mods"))
MIC_MODES = (("off", "Apagado"), ("push", "Pulsar para hablar"), ("always", "Siempre escuchando"))
WHISPER_MODELS = (("base", "Rápido (base, ~150 MB)"), ("small", "Equilibrado (small, ~500 MB)"),
                  ("medium", "Preciso (medium, ~1.5 GB)"))
LANGUAGES = (("es", "Español"), ("en", "Inglés"), ("pt", "Portugués"), ("", "Detectar solo"))
POSITIONS = (("left", "Izquierda"), ("center", "Centro"), ("right", "Derecha"))
PHASES = {"": ("idle", "En espera"), "thinking": ("warn", "Pensando…"), "voice": ("warn", "Preparando la voz…"),
          "speaking": ("ok", "Hablando")}
MIC_STATES = {"off": ("idle", "Apagado"), "ready": ("ok", "Escuchando"), "recording": ("warn", "Grabando…"),
              "transcribing": ("warn", "Pasando a texto…"), "error": ("error", "Error")}


def narrow(cmb):
    """Que un combo con textos largos (voces, micrófonos) no ensanche la página."""
    cmb.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
    cmb.setMinimumContentsLength(14)
    return cmb


def swap(*pages):
    """Páginas que se alternan (como un QStackedWidget, pero cada una con su propio alto)."""
    def show(index):
        for i, page in enumerate(pages):
            page.setVisible(i == index)
    return show


class LevelMeter(QWidget):
    """Vúmetro del micrófono: renglón de bloques como el de un equipo de audio."""

    BLOCKS = 24

    def __init__(self, parent=None):
        super().__init__(parent)
        self.value = 0.0
        self.setFixedHeight(12)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        theme.changed.connect(lambda _: self.update())

    def sizeHint(self):
        return QSize(220, 12)

    def set_value(self, value):
        value = max(0.0, min(1.0, value))
        if abs(value - self.value) > 0.01:
            self.value = value
            self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        gap = 2
        w = (self.width() - gap * (self.BLOCKS - 1)) / self.BLOCKS
        lit = round(self.value * self.BLOCKS)
        for i in range(self.BLOCKS):
            if i < lit:
                color = theme.color("shu" if i >= self.BLOCKS * 0.8 else "ink_2")
            else:
                color = theme.color("line")
            p.fillRect(QRectF(i * (w + gap), 0, w, self.height()), color)
        p.end()
