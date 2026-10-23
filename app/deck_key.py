"""Control Deck: una tecla de la botonera, dibujada como la tecla de un equipo."""
from __future__ import annotations

from typing import Any, Dict, Optional

from PySide6.QtCore import (
    QRect,
    QSize,
    Qt,
    Signal,
)
from PySide6.QtGui import QFont, QFontMetrics, QPainter, QPen
from PySide6.QtWidgets import (
    QSizePolicy,
    QToolButton,
    QWidget,
)

from ui_theme import theme
import ui_kit as ui
from deck_obs_worker import (WinHotKeyFilter, OBSWorkerSignals, OBSWorker)  # noqa: F401
from deck_dialogs import (_dialog_layout, _save_cancel_buttons, KeyCaptureDialog, DeckButtonDialog, EventRuleDialog)  # noqa: F401


class DeckButtonWidget(QWidget):
    """Una tecla de la botonera, dibujada como la tecla de un equipo.

    - Leyenda arriba a la izquierda con la hotkey; ⚙ arriba a la derecha para configurarla.
    - Nombre al centro; los toggles muestran una luz ON/OFF abajo.
    - La tecla de pánico ("Silenciar todo") tiene borde bermellón y se pinta entera de bermellón
      solo mientras está silenciando (en rojo todo el tiempo parecía estar siempre activa).
    """

    clicked = Signal(int)
    configure_requested = Signal(int)

    def __init__(self, button_id: int, button_data: Dict[str, Any], is_dark: bool = False, parent=None):
        super().__init__(parent)
        self.button_id = button_id
        self.button_data = button_data
        self._state: Optional[bool] = None
        self._pressed = False

        self.setMinimumSize(132, 96)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        self.setCursor(Qt.PointingHandCursor)
        self.setAttribute(Qt.WA_Hover, True)

        self.btn_gear = QToolButton(self)
        self.btn_gear.setObjectName("keyGear")
        self.btn_gear.setText("⚙")
        self.btn_gear.setFont(theme.font("symbol", 16))
        self.btn_gear.setFixedSize(22, 22)
        self.btn_gear.setCursor(Qt.PointingHandCursor)
        self.btn_gear.setToolTip("Configurar este botón")
        self.btn_gear.clicked.connect(lambda: self.configure_requested.emit(self.button_id))

        theme.changed.connect(self.update)
        self.update_view()

    def sizeHint(self) -> QSize:
        return QSize(160, 100)

    # --- Datos ---
    def _action_id(self) -> str:
        return (self.button_data.get("action_id") or "").strip()

    def _label(self) -> str:
        label = (self.button_data.get("label") or "").strip()
        if not label:
            act = self._action_id()
            label = act if act else f"Botón {self.button_id + 1}"
        return label

    def _is_panic(self) -> bool:
        return self._action_id() == "panic"

    def update_view(self, toggle_state: Optional[bool] = None):
        self._state = toggle_state
        hk = (self.button_data.get("hotkey") or "").strip()
        act = self._action_id()
        tip = [self._label(), f"Acción: {act or 'ninguna'}"]
        if hk:
            tip.append(f"Hotkey: {hk}")
        self.setToolTip("\n".join(tip))
        if bool(self.btn_gear.property("onShu")) != self._is_panic():
            self.btn_gear.setProperty("onShu", self._is_panic())
            ui.repolish(self.btn_gear)
        self.update()

    # --- Dibujo ---
    def resizeEvent(self, event):
        self.btn_gear.move(self.width() - self.btn_gear.width() - 5, 5 + (2 if self._pressed else 0))
        super().resizeEvent(event)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.TextAntialiasing, True)
        t = theme
        panic = self._is_panic() and bool(self._state)   # pánico activo: tecla entera en bermellón
        panic_key = self._is_panic()
        empty = not self._action_id()
        pressed = self._pressed
        hover = self.underMouse()

        w, h = self.width(), self.height()
        edge = 1 if pressed else 3
        top = 2 if pressed else 0
        face = QRect(0, top, w, h - top - edge)

        if panic:
            face_color = t.color("shu_press" if pressed else "shu")
            ink, ink_soft = t.color("on_shu"), t.color("on_shu")
            edge_color = t.color("shu_edge")
            border = t.color("shu_edge")
        else:
            face_color = t.color("key_press" if pressed else ("field_ro" if empty else "key_face"))
            ink = t.color("ink_3" if empty else "ink")
            ink_soft = t.color("ink_2")
            edge_color = t.color("key_edge")
            border = t.color("ink_3" if hover else "line_strong")
            if panic_key:
                border = t.color("shu")            # apagada: se reconoce como la de pánico por el borde

        p.fillRect(face, face_color)
        p.fillRect(QRect(0, h - edge, w, edge), edge_color)
        p.setPen(QPen(border, 1))
        p.setBrush(Qt.NoBrush)
        p.drawRect(QRect(0, top, w - 1, h - top - 1))

        # Leyenda de la hotkey (arriba a la izquierda)
        hk = (self.button_data.get("hotkey") or "").strip()
        if hk:
            f = t.font("mono", 11, QFont.Bold)
            p.setFont(f)
            tw = QFontMetrics(f).horizontalAdvance(hk)
            tag = QRect(8, face.top() + 8, tw + 10, 17)
            p.setPen(QPen(ink_soft if not panic else ink, 1))
            p.drawRect(tag.adjusted(0, 0, -1, -1))
            p.drawText(tag, Qt.AlignCenter, hk)

        # Luz de estado (toggles) o aviso de tecla vacía
        bottom_reserved = 0
        if self._state is not None:
            bottom_reserved = 22
            on = bool(self._state)
            led = QRect(0, 0, 16, 5)
            caption = "ACTIVO" if on else "APAGADO"
            f = t.font("ui", 10, QFont.Bold, letter_spacing=0.8)
            tw = QFontMetrics(f).horizontalAdvance(caption)
            total = led.width() + 6 + tw
            x = (w - total) // 2
            y = face.bottom() - 14
            led.moveTo(x, y)
            if panic:
                led_color = t.color("on_shu") if on else t.color("shu_edge")
            else:
                led_color = t.state_color("ok", "dot") if on else t.color("line_strong")
            p.fillRect(led, led_color)
            p.setFont(f)
            p.setPen(ink if (on or panic) else ink_soft)
            p.drawText(QRect(x + led.width() + 6, y - 6, tw + 4, 17), Qt.AlignVCenter | Qt.AlignLeft, caption)
        elif empty:
            bottom_reserved = 22
            f = t.font("ui", 10, QFont.Bold, letter_spacing=0.8)
            p.setFont(f)
            p.setPen(t.color("ink_3"))
            p.drawText(QRect(0, face.bottom() - 20, w, 16), Qt.AlignCenter, "SIN ACCIÓN")

        # Nombre
        p.setFont(t.font("ui", 13, QFont.DemiBold))
        p.setPen(ink)
        text_rect = QRect(10, face.top() + 28, w - 20, face.height() - 28 - bottom_reserved - 6)
        p.drawText(text_rect, Qt.AlignCenter | Qt.TextWordWrap, self._label())

    # --- Interacción ---
    def mousePressEvent(self, event):
        if event.button() == Qt.LeftButton:
            self._pressed = True
            self.btn_gear.move(self.btn_gear.x(), 7)
            self.update()
            self.clicked.emit(self.button_id)
        elif event.button() == Qt.RightButton:
            self.configure_requested.emit(self.button_id)

    def mouseReleaseEvent(self, event):
        if self._pressed:
            self._pressed = False
            self.btn_gear.move(self.btn_gear.x(), 5)
            self.update()
