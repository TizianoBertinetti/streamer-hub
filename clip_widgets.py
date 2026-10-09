"""Widgets pintados a mano del Clipper (leen los colores de `theme`, ver CLAUDE.md).

ActivityGraph   barras del chat por segundo (las que superan el ritmo normal, en bermellón)
TrimBar         línea de tiempo del editor: entrada y salida arrastrables y cabezal
RegionPicker    un cuadro del video donde se marca con el mouse la cámara o el juego
VideoView       el video del reproductor (QVideoSink), con el fondo del tema
"""
from __future__ import annotations

from PySide6.QtCore import QPointF, QRectF, QSize, Qt, Signal
from PySide6.QtGui import QFont, QImage, QPainter, QPen, QPixmap, QPolygonF
from PySide6.QtWidgets import QSizePolicy, QWidget

from ui_theme import theme


def clock(t: float, tenths=True) -> str:
    t = max(0.0, t)
    m, s = divmod(t, 60)
    return f"{int(m)}:{s:04.1f}" if tenths else f"{int(m)}:{int(s):02d}"


class _Painted(QWidget):
    def __init__(self, parent=None):
        super().__init__(parent)
        theme.changed.connect(lambda *_: self.update())


class ActivityGraph(_Painted):
    """Mensajes (con peso) por segundo de los últimos 90 s."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.values: list[float] = []
        self.level = 0.0        # por encima de esto la barra va en bermellón
        self.setMinimumHeight(30)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

    def sizeHint(self):
        return QSize(220, 30)

    def set_values(self, values, level=0.0):
        self.values = list(values)[-90:]
        self.level = level
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        r = self.rect().adjusted(0, 0, -1, -1)
        p.fillRect(r, theme.color("field"))
        p.setPen(QPen(theme.color("line"), 1))
        p.drawRect(r)
        if not self.values:
            return
        top = max(max(self.values), self.level * 1.4, 3.0)
        n = 90
        bw = (r.width() - 2) / n
        start = n - len(self.values)
        for i, v in enumerate(self.values):
            if v <= 0:
                continue
            h = max(1.0, (r.height() - 4) * min(1.0, v / top))
            x = r.left() + 1 + (start + i) * bw
            color = theme.color("shu") if self.level and v > self.level else theme.color("ink_3")
            p.fillRect(QRectF(x, r.bottom() - 1 - h, max(1.0, bw - 1), h), color)


class VodGraph(_Painted):
    """El chat a lo largo de todo un VOD: barras por tramo (lo que falta medir queda vacío), la voz
    como una línea añil (cuánto más fuerte que lo normal) y una marca bermellón en cada momento
    encontrado. Al pasar el mouse muestra la hora del VOD."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.values: list = []      # ritmo de cada muestra (None = todavía no se midió)
        self.marks: list[float] = []   # momentos, en fracción del VOD
        self.voice: list = []          # dB sobre lo normal a lo largo del VOD (None = sin medir)
        self.duration = 0.0
        self.setMinimumHeight(64)
        self.setMouseTracking(True)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

    def sizeHint(self):
        return QSize(320, 64)

    def set_values(self, values, duration=None):
        self.values = list(values)
        if duration is not None:
            self.duration = duration
        self.update()

    def set_voice(self, values):
        self.voice = list(values)
        self.update()

    def set_marks(self, marks):
        self.marks = list(marks)
        self.update()

    def clear(self):
        self.values, self.marks, self.voice = [], [], []
        self.update()

    def mouseMoveEvent(self, event):
        if self.duration and self.width() > 2:
            frac = min(1.0, max(0.0, event.position().x() / self.width()))
            t = int(frac * self.duration)
            self.setToolTip(f"{t // 3600}:{t % 3600 // 60:02d}:{t % 60:02d}")

    def paintEvent(self, _event):
        p = QPainter(self)
        r = self.rect().adjusted(0, 0, -1, -1)
        p.fillRect(r, theme.color("field"))
        p.setPen(QPen(theme.color("line"), 1))
        p.drawRect(r)
        inner = r.adjusted(1, 2, -1, -2)
        n = len(self.values)
        cols = max(1, int(inner.width()))
        if n:
            # Cada columna muestra el máximo de sus muestras (un pico corto no se pierde)
            per = n / cols
            col_vals = []
            for c in range(cols):
                chunk = [v for v in self.values[int(c * per):max(int((c + 1) * per), int(c * per) + 1)]
                         if v is not None]
                col_vals.append(max(chunk) if chunk else None)
            known = sorted(v for v in col_vals if v is not None)
            # Tope: un poco más que casi todo, para que los picos se vean pero no aplasten el resto
            top = max(known[int(len(known) * 0.98)] * 1.15, 0.5) if known else 1.0
            for c, v in enumerate(col_vals):
                if not v:
                    continue
                h = max(1.0, inner.height() * min(1.0, v / top))
                p.fillRect(QRectF(inner.left() + c, inner.bottom() - h, 1, h), theme.color("ink_3"))
        if self.voice:
            # La voz: hasta +6 dB sobre lo normal queda abajo; +12 (un grito) a media altura, +18 arriba
            p.setRenderHint(QPainter.Antialiasing, True)
            p.setPen(QPen(theme.color("ai"), 1.2))
            n = len(self.voice)
            prev = None
            for i, v in enumerate(self.voice):
                if v is None:
                    prev = None
                    continue
                x = inner.left() + (i + 0.5) / n * inner.width()
                y = inner.bottom() - inner.height() * min(1.0, max(0.0, v - 6.0) / 12.0)
                if prev is not None:
                    p.drawLine(prev, QPointF(x, y))
                prev = QPointF(x, y)
            p.setRenderHint(QPainter.Antialiasing, False)
        p.setPen(QPen(theme.color("shu"), 2))
        for m in self.marks:
            x = inner.left() + m * inner.width()
            p.drawLine(QPointF(x, inner.top()), QPointF(x, inner.bottom()))


class TrimBar(_Painted):
    """Recorte del clip: dos manijas (entrada y salida) y el cabezal de reproducción."""

    seek = Signal(float)
    range_changed = Signal(float, float)

    HANDLE = 7
    MIN_LEN = 1.0

    def __init__(self, parent=None):
        super().__init__(parent)
        self.duration = 0.0
        self.in_t = 0.0
        self.out_t = 0.0
        self.pos_t = 0.0
        self.marks: list[float] = []     # momentos del chat (rayitas)
        self._drag = None
        self.setMinimumHeight(54)
        self.setMouseTracking(True)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)

    def set_clip(self, duration, in_t, out_t, marks=()):
        self.duration = max(0.0, float(duration))
        self.in_t = max(0.0, min(in_t, self.duration))
        self.out_t = max(self.in_t, min(out_t or self.duration, self.duration))
        self.marks = list(marks)
        self.update()

    def set_pos(self, t):
        self.pos_t = t
        self.update()

    def set_range(self, in_t, out_t):
        self.in_t, self.out_t = in_t, out_t
        self.update()

    # --- Geometría ---
    def _track(self) -> QRectF:
        return QRectF(self.HANDLE, 16, self.width() - 2 * self.HANDLE - 1, self.height() - 34)

    def _x(self, t):
        tr = self._track()
        return tr.left() + (t / self.duration if self.duration else 0) * tr.width()

    def _t(self, x):
        tr = self._track()
        return min(self.duration, max(0.0, (x - tr.left()) / max(tr.width(), 1) * self.duration))

    # --- Pintado ---
    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, False)
        tr = self._track()
        font = theme.font("mono", 11)
        p.setFont(font)
        p.fillRect(tr, theme.color("field"))
        if self.duration:
            sel = QRectF(self._x(self.in_t), tr.top(), self._x(self.out_t) - self._x(self.in_t), tr.height())
            p.fillRect(sel, theme.color("select_bg"))
            # Rayas cada 5 s
            p.setPen(QPen(theme.color("ruled"), 1))
            step = 5 if self.duration <= 90 else 10
            t = step
            while t < self.duration:
                x = self._x(t)
                p.drawLine(QPointF(x, tr.bottom() - 5), QPointF(x, tr.bottom()))
                t += step
            p.setPen(QPen(theme.color("ai"), 1))
            for m in self.marks:
                x = self._x(m)
                p.drawLine(QPointF(x, tr.top() + 3), QPointF(x, tr.top() + 9))
        p.setPen(QPen(theme.color("line_strong"), 1))
        p.drawRect(tr)
        if not self.duration:
            return
        for t in (self.in_t, self.out_t):
            x = self._x(t)
            handle = QRectF(x - self.HANDLE / 2, tr.top() - 4, self.HANDLE, tr.height() + 8)
            p.fillRect(handle, theme.color("shu"))
            p.setPen(QPen(theme.color("shu_edge"), 1))
            p.drawRect(handle)
        # Cabezal
        x = self._x(self.pos_t)
        p.setPen(QPen(theme.color("ink"), 2))
        p.drawLine(QPointF(x, tr.top() - 8), QPointF(x, tr.bottom() + 2))
        p.setBrush(theme.color("ink"))
        p.setPen(Qt.NoPen)
        p.drawPolygon(QPolygonF([QPointF(x - 5, 2), QPointF(x + 5, 2), QPointF(x, 9)]))
        # Tiempos
        p.setPen(theme.color("ink_2"))
        bottom = QRectF(0, tr.bottom() + 4, self.width(), 14)
        p.drawText(bottom, Qt.AlignLeft | Qt.AlignVCenter, f"Entrada {clock(self.in_t)}")
        p.drawText(bottom, Qt.AlignHCenter | Qt.AlignVCenter, f"Dura {clock(self.out_t - self.in_t)}")
        p.drawText(bottom, Qt.AlignRight | Qt.AlignVCenter, f"Salida {clock(self.out_t)}")

    # --- Mouse ---
    def mousePressEvent(self, e):
        if not self.duration or e.button() != Qt.LeftButton:
            return
        x = e.position().x()
        if abs(x - self._x(self.in_t)) <= 8:
            self._drag = "in"
        elif abs(x - self._x(self.out_t)) <= 8:
            self._drag = "out"
        else:
            self._drag = "pos"
            self.pos_t = self._t(x)
            self.seek.emit(self.pos_t)
        self.update()

    def mouseMoveEvent(self, e):
        x = e.position().x()
        if not self._drag:
            near = self.duration and min(abs(x - self._x(self.in_t)), abs(x - self._x(self.out_t))) <= 8
            self.setCursor(Qt.SizeHorCursor if near else Qt.PointingHandCursor)
            return
        t = self._t(x)
        if self._drag == "in":
            self.in_t = min(t, self.out_t - self.MIN_LEN)
            self.seek.emit(self.in_t)
        elif self._drag == "out":
            self.out_t = max(t, self.in_t + self.MIN_LEN)
            self.seek.emit(self.out_t)
        else:
            self.pos_t = t
            self.seek.emit(t)
        self.update()

    def mouseReleaseEvent(self, _e):
        if self._drag in ("in", "out"):
            self.range_changed.emit(self.in_t, self.out_t)
        self._drag = None


class VideoView(_Painted):
    """Pantalla del reproductor: recibe los cuadros de un QVideoSink y los dibuja sin deformar."""

    def __init__(self, parent=None):
        super().__init__(parent)
        from PySide6.QtMultimedia import QVideoSink
        self.sink = QVideoSink(self)
        self.sink.videoFrameChanged.connect(self._on_frame)
        self.image = QImage()
        self.setMinimumSize(320, 180)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)

    def sizeHint(self):
        return QSize(480, 270)

    def hasHeightForWidth(self):
        return True

    def heightForWidth(self, w):
        return int(w * 9 / 16)

    def _on_frame(self, frame):
        if frame.isValid():
            self.image = frame.toImage()
            self.update()

    def clear(self):
        self.image = QImage()
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.fillRect(self.rect(), theme.color("preview_bg"))
        if self.image.isNull():
            p.setPen(theme.color("preview_ink"))
            p.drawText(self.rect(), Qt.AlignCenter, "Elegí un clip")
            return
        img = self.image.size().scaled(self.size(), Qt.KeepAspectRatio)
        target = QRectF((self.width() - img.width()) / 2, (self.height() - img.height()) / 2,
                        img.width(), img.height())
        p.setRenderHint(QPainter.SmoothPixmapTransform, True)
        p.drawImage(target, self.image)


class RegionPicker(_Painted):
    """Un cuadro del clip con la cámara y el juego marcados; se arrastra para marcar de nuevo."""

    changed = Signal(str, list)      # "cam" | "game", [x, y, ancho, alto] en fracciones

    COLORS = {"cam": "shu", "game": "ai"}
    NAMES = {"cam": "CÁMARA", "game": "JUEGO"}

    def __init__(self, parent=None):
        super().__init__(parent)
        self.pixmap = QPixmap()
        self.regions = {"cam": None, "game": None}
        self.mode = "cam"
        self._start = None
        self.setMinimumSize(320, 180)
        self.setCursor(Qt.CrossCursor)

    def sizeHint(self):
        return QSize(480, 270)

    def hasHeightForWidth(self):
        return True

    def heightForWidth(self, w):
        return int(w * 9 / 16)

    def set_image(self, pixmap: QPixmap):
        self.pixmap = pixmap
        self.update()

    def set_regions(self, cam, game):
        self.regions = {"cam": cam, "game": game}
        self.update()

    def _frame(self) -> QRectF:
        r = QRectF(self.rect()).adjusted(1, 1, -1, -1)
        if self.pixmap.isNull():
            ratio = 16 / 9
        else:
            ratio = self.pixmap.width() / max(1, self.pixmap.height())
        w, h = r.width(), r.width() / ratio
        if h > r.height():
            h, w = r.height(), r.height() * ratio
        return QRectF(r.left() + (r.width() - w) / 2, r.top() + (r.height() - h) / 2, w, h)

    def paintEvent(self, _event):
        p = QPainter(self)
        f = self._frame()
        p.fillRect(self.rect(), theme.color("preview_bg"))
        if not self.pixmap.isNull():
            p.drawPixmap(f.toRect(), self.pixmap)
        else:
            p.setPen(theme.color("preview_ink"))
            p.drawText(f, Qt.AlignCenter, "Elegí un clip")
        tag_font = theme.font("ui", 10, QFont.Bold)
        p.setFont(tag_font)
        for kind in ("game", "cam"):
            reg = self.regions.get(kind)
            if not reg:
                continue
            x, y, w, h = reg
            rr = QRectF(f.left() + x * f.width(), f.top() + y * f.height(), w * f.width(), h * f.height())
            color = theme.color(self.COLORS[kind])
            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(color, 3 if kind == self.mode else 2,
                          Qt.SolidLine if kind == self.mode else Qt.DashLine))
            p.drawRect(rr)
            tag = QRectF(rr.left(), rr.top(), 70, 18)
            p.fillRect(tag, color)
            p.setPen(theme.color("on_shu"))
            p.drawText(tag, Qt.AlignCenter, self.NAMES[kind])

    def _norm(self, pos):
        f = self._frame()
        return (min(1.0, max(0.0, (pos.x() - f.left()) / max(f.width(), 1))),
                min(1.0, max(0.0, (pos.y() - f.top()) / max(f.height(), 1))))

    def mousePressEvent(self, e):
        if e.button() == Qt.LeftButton and not self.pixmap.isNull():
            self._start = self._norm(e.position())

    def mouseMoveEvent(self, e):
        if self._start is None:
            return
        x0, y0 = self._start
        x1, y1 = self._norm(e.position())
        self.regions[self.mode] = [min(x0, x1), min(y0, y1), abs(x1 - x0), abs(y1 - y0)]
        self.update()

    def mouseReleaseEvent(self, _e):
        if self._start is None:
            return
        self._start = None
        reg = self.regions.get(self.mode)
        if reg and reg[2] > 0.03 and reg[3] > 0.03:
            self.changed.emit(self.mode, [round(v, 4) for v in reg])
        self.update()
