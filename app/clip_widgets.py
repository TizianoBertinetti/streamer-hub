"""Widgets pintados a mano del Clipper (leen los colores de `theme`, ver CLAUDE.md).

ActivityGraph   barras del chat por segundo (las que superan el ritmo normal, en bermellón)
TrimBar         línea de tiempo del editor: entrada y salida arrastrables y cabezal
RegionPicker    un cuadro del video donde se marca con el mouse la cámara, el juego o el recorte
VideoView       el video del reproductor (QVideoSink): como se grabó o armado como va a salir
"""
from __future__ import annotations

from PySide6.QtCore import QPointF, QRectF, QSize, Qt, Signal
from PySide6.QtGui import (
    QBrush, QColor, QFont, QFontMetricsF, QImage, QPainter, QPainterPath, QPen, QPixmap, QPolygonF,
)
from PySide6.QtWidgets import QSizePolicy, QWidget

import clip_render as render
import clip_subs as subs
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
        self.cuts: list = []             # tramos del medio que se quitan [(desde, hasta)]
        self.cut_from = None             # inicio de un tramo a medio marcar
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

    def set_cuts(self, cuts, cut_from=None):
        self.cuts = [tuple(c) for c in cuts or []]
        self.cut_from = cut_from
        self.update()

    def kept(self):
        """Lo que dura el clip sin los tramos quitados."""
        gone = sum(min(b, self.out_t) - max(a, self.in_t) for a, b in self.cuts
                   if min(b, self.out_t) > max(a, self.in_t))
        return self.out_t - self.in_t - gone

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
            for a, b in self.cuts:           # tramos quitados: el fondo de la barra con rayas
                gone = QRectF(self._x(a), tr.top(), self._x(b) - self._x(a), tr.height())
                p.fillRect(gone, theme.color("field"))
                p.fillRect(gone, QBrush(theme.color("ink_3"), Qt.BDiagPattern))
            if self.cut_from is not None:
                x = self._x(self.cut_from)
                p.setPen(QPen(theme.color("ink_2"), 1, Qt.DashLine))
                p.drawLine(QPointF(x, tr.top()), QPointF(x, tr.bottom()))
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
        p.drawText(bottom, Qt.AlignHCenter | Qt.AlignVCenter, f"Dura {clock(self.kept())}")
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
    """Pantalla del reproductor: recibe los cuadros de un QVideoSink. Con `result` prendido arma en
    vivo el video como va a salir (formato, zonas y textos); si no, muestra el clip como se grabó."""

    # Colores del video (los mismos que quema ffmpeg), no de la interfaz
    TEXT, HOT, EDGE = QColor(255, 255, 255), QColor(255, 225, 0), QColor(0, 0, 0)

    def __init__(self, parent=None):
        super().__init__(parent)
        from PySide6.QtMultimedia import QVideoSink
        self.sink = QVideoSink(self)
        self.sink.videoFrameChanged.connect(self._on_frame)
        self.image = QImage()
        self.result = True
        self.layout_args = ("original", None, None, None)
        self.groups, self.title, self.style, self.upper, self.text_opts = [], "", "karaoke", False, {}
        self.t = 0.0
        self.setMinimumSize(320, 180)
        policy = QSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        policy.setHeightForWidth(True)
        self.setSizePolicy(policy)

    def sizeHint(self):
        return QSize(480, self.heightForWidth(480))

    def hasHeightForWidth(self):
        return True

    def heightForWidth(self, w):
        # El resultado vertical necesita más alto para verse de un tamaño razonable
        tall = self.result and self.layout_args[0] != "original"
        return int(min(w * 0.8, 540)) if tall else int(w * 9 / 16)

    def set_result(self, on):
        self.result = bool(on)
        self.updateGeometry()
        self.update()

    def set_layout(self, layout, cam=None, game=None, crop=None):
        self.layout_args = (layout, cam, game, crop)
        self.updateGeometry()
        self.update()

    def set_texts(self, groups, title="", style="karaoke", upper=False, opts=None):
        self.groups, self.title, self.style, self.upper = list(groups), title, style, upper
        self.text_opts = dict(opts or {})
        self.update()

    def set_time(self, t):
        self.t = t
        if self.result and self.groups:
            self.update()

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
        p.setRenderHint(QPainter.SmoothPixmapTransform, True)
        iw, ih = self.image.width(), self.image.height()
        if self.result:
            ow, oh, parts, blur = render.layout_parts(self.layout_args[0], iw, ih, *self.layout_args[1:])
        else:
            ow, oh, parts, blur = iw, ih, [((0, 0, iw, ih), (0, 0, iw, ih))], False
        fit = QSize(ow, oh).scaled(self.size(), Qt.KeepAspectRatio)
        canvas = QRectF((self.width() - fit.width()) / 2, (self.height() - fit.height()) / 2,
                        fit.width(), fit.height())
        k = canvas.width() / ow
        p.setClipRect(canvas)
        if blur:
            # Fondo desenfocado: el cuadro achicado a casi nada y vuelto a agrandar
            bw = min(iw, ih * ow / oh)
            small = self.image.copy(int((iw - bw) / 2), 0, int(bw), ih).scaled(
                27, 48, Qt.IgnoreAspectRatio, Qt.SmoothTransformation)
            p.drawImage(canvas, small)
        for src, dst in parts:
            p.drawImage(QRectF(canvas.left() + dst[0] * k, canvas.top() + dst[1] * k, dst[2] * k, dst[3] * k),
                        self.image, QRectF(*src))
        if self.result:
            self._draw_texts(p, canvas, ow, oh)

    # --- Textos (una aproximación a lo que después quema ffmpeg con el .ass) ---
    def _draw_texts(self, p, canvas, ow, oh):
        group = next((g for g in self.groups if g["s"] <= self.t < g["e"]), None)
        if not self.title and not group:
            return
        m = subs.text_layout(ow, oh, self.text_opts, self.style)
        k = canvas.height() / oh
        p.setRenderHint(QPainter.Antialiasing, True)
        if self.title:
            self._draw_block(p, canvas, [(w, False) for w in self.title.split()], m["title_size"] * k,
                             m["title_outline"] * k, True, 60 * k, top=canvas.top() + m["title_margin"] * k)
        if group:
            words = group["words"]
            hot = -1
            if self.style == "karaoke":
                hot = max((i for i, w in enumerate(words) if i == 0 or w["s"] <= self.t), default=0)
            texts = [(w["w"].upper() if self.upper else w["w"], i == hot) for i, w in enumerate(words)]
            self._draw_block(p, canvas, texts, m["size"] * k, m["outline"] * k, self.style == "box", 60 * k,
                             bottom=canvas.bottom() - m["margin_v"] * k)

    def _draw_block(self, p, canvas, words, px, edge, box, margin, top=None, bottom=None):
        """Líneas centradas de palabras (texto, resaltada): con borde negro o sobre una caja."""
        font = QFont("Arial Black")
        font.setPixelSize(max(5, round(px * 0.71)))     # el tamaño del .ass es el alto de línea, no el de la letra
        fm = QFontMetricsF(font)
        space = fm.horizontalAdvance(" ")
        max_w = canvas.width() - 2 * margin
        lines, cur, cur_w = [], [], 0.0
        for text, hot in words:
            w = fm.horizontalAdvance(text)
            if cur and cur_w + space + w > max_w:
                lines.append((cur, cur_w))
                cur, cur_w = [], 0.0
            cur_w += (space if cur else 0.0) + w
            cur.append((text, hot, w))
        if cur:
            lines.append((cur, cur_w))
        y = top if top is not None else bottom - fm.height() * len(lines)
        for line, width in lines:
            x = canvas.center().x() - width / 2
            if box:
                p.fillRect(QRectF(x - edge, y - edge / 2, width + 2 * edge, fm.height() + edge), self.EDGE)
            for text, hot, w in line:
                path = QPainterPath()
                path.addText(x, y + fm.ascent(), font, text)
                if not box:
                    p.strokePath(path, QPen(self.EDGE, 2 * edge, Qt.SolidLine, Qt.RoundCap, Qt.RoundJoin))
                p.fillPath(path, self.HOT if hot else self.TEXT)
                x += w + space
            y += fm.height()


class RegionPicker(_Painted):
    """Un cuadro del clip con las zonas marcadas. Arrastrando afuera de las zonas se marca una nueva;
    adentro de una se mueve, y de sus bordes o esquinas se le cambia el tamaño. Solo se ven (y se
    pueden marcar) las zonas de `kinds`: las que usa el formato elegido."""

    changed = Signal(str, list)      # "cam" | "game" | "crop", [x, y, ancho, alto] en fracciones
    mode_picked = Signal(str)        # se agarró una zona que no era la que se estaba marcando

    GRIP = 7        # píxeles alrededor del borde que cuentan como agarrarlo
    MIN = 0.03      # lado mínimo de una zona (fracción del cuadro)

    COLORS = {"cam": "shu", "game": "ai", "crop": "shu"}
    NAMES = {"cam": "CÁMARA", "game": "JUEGO", "crop": "RECORTE"}

    def __init__(self, parent=None):
        super().__init__(parent)
        self.pixmap = QPixmap()
        self.regions = {"cam": None, "game": None, "crop": None}
        self.kinds = ("cam", "game")
        self.mode = "cam"
        self.outline = None     # lo que de verdad entra en el video (la zona, llevada a su proporción)
        self._drag = None
        self.setMinimumSize(320, 180)
        self.setMouseTracking(True)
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

    def set_regions(self, cam, game, crop=None):
        self.regions = {"cam": cam, "game": game, "crop": crop}
        self.update()

    def set_kinds(self, kinds, mode=None):
        self.kinds = tuple(kinds)
        self.mode = mode if mode in self.kinds else (self.kinds[0] if self.kinds else "")
        self.setCursor(Qt.CrossCursor if self.kinds else Qt.ArrowCursor)
        self.update()

    def set_outline(self, rect):
        self.outline = rect
        self.update()

    def _rect(self, reg) -> QRectF:
        f = self._frame()
        x, y, w, h = reg
        return QRectF(f.left() + x * f.width(), f.top() + y * f.height(), w * f.width(), h * f.height())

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
        if self.outline and self.kinds and self._drag is None:
            # Lo que queda afuera del video se oscurece
            out = self._rect(self.outline)
            shade = theme.color("preview_bg")
            shade.setAlpha(150)
            for part in (QRectF(f.left(), f.top(), f.width(), out.top() - f.top()),
                         QRectF(f.left(), out.bottom(), f.width(), f.bottom() - out.bottom()),
                         QRectF(f.left(), out.top(), out.left() - f.left(), out.height()),
                         QRectF(out.right(), out.top(), f.right() - out.right(), out.height())):
                if part.width() > 0 and part.height() > 0:
                    p.fillRect(part, shade)
            cam = self.regions.get("cam") if "cam" in self.kinds else None
            if cam and not self.pixmap.isNull():      # la cámara también entra en el video: sin oscurecer
                x, y, w, h = cam
                pw, ph = self.pixmap.width(), self.pixmap.height()
                p.drawPixmap(self._rect(cam), self.pixmap, QRectF(x * pw, y * ph, w * pw, h * ph))
            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(theme.color("preview_ink"), 1, Qt.DashLine))
            p.drawRect(out)
        for kind in sorted(self.kinds, key=lambda k: k == self.mode):     # la que se está marcando, encima
            reg = self.regions.get(kind)
            if not reg:
                continue
            rr = self._rect(reg)
            color = theme.color(self.COLORS[kind])
            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(color, 3 if kind == self.mode else 2,
                          Qt.SolidLine if kind == self.mode else Qt.DashLine))
            p.drawRect(rr)
            tag = QRectF(rr.left(), rr.top(), 70, 18)
            p.fillRect(tag, color)
            p.setPen(theme.color("on_shu"))
            p.drawText(tag, Qt.AlignCenter, self.NAMES[kind])
            if kind == self.mode:       # manijas: de las esquinas se cambia el tamaño
                for corner in (rr.topLeft(), rr.topRight(), rr.bottomLeft(), rr.bottomRight()):
                    p.fillRect(QRectF(corner.x() - 4, corner.y() - 4, 8, 8), color)

    def _norm(self, pos):
        f = self._frame()
        return (min(1.0, max(0.0, (pos.x() - f.left()) / max(f.width(), 1))),
                min(1.0, max(0.0, (pos.y() - f.top()) / max(f.height(), 1))))

    def _hit(self, pos):
        """(zona, agarre) bajo el mouse. Agarre: "move" o los bordes que toca ("l", "rt", "b"…)."""
        g = self.GRIP
        for kind in sorted(self.kinds, key=lambda k: k != self.mode):     # primero la que se está marcando
            reg = self.regions.get(kind)
            if not reg:
                continue
            r = self._rect(reg)
            if not r.adjusted(-g, -g, g, g).contains(pos):
                continue
            grip = "l" if abs(pos.x() - r.left()) <= g else "r" if abs(pos.x() - r.right()) <= g else ""
            grip += "t" if abs(pos.y() - r.top()) <= g else "b" if abs(pos.y() - r.bottom()) <= g else ""
            return kind, grip or "move"
        return None, ""

    CURSORS = {"move": Qt.SizeAllCursor, "l": Qt.SizeHorCursor, "r": Qt.SizeHorCursor, "t": Qt.SizeVerCursor,
               "b": Qt.SizeVerCursor, "lt": Qt.SizeFDiagCursor, "rb": Qt.SizeFDiagCursor,
               "rt": Qt.SizeBDiagCursor, "lb": Qt.SizeBDiagCursor}

    def mousePressEvent(self, e):
        if e.button() != Qt.LeftButton or self.pixmap.isNull() or not self.kinds:
            return
        kind, grip = self._hit(e.position())
        if kind and kind != self.mode:
            self.mode = kind
            self.mode_picked.emit(kind)
        old = self.regions.get(self.mode)
        # (agarre, dónde empezó, zona al empezar): fuera de toda zona se dibuja una nueva
        self._drag = (grip if kind else "new", self._norm(e.position()), list(old) if old else None)
        self.update()

    def mouseMoveEvent(self, e):
        if self._drag is None:
            _kind, grip = self._hit(e.position())
            self.setCursor(self.CURSORS.get(grip, Qt.CrossCursor) if self.kinds else Qt.ArrowCursor)
            return
        grip, (x0, y0), old = self._drag
        x1, y1 = self._norm(e.position())
        if grip == "new":
            reg = [min(x0, x1), min(y0, y1), abs(x1 - x0), abs(y1 - y0)]
        elif grip == "move":
            reg = [min(max(0.0, old[0] + x1 - x0), 1 - old[2]), min(max(0.0, old[1] + y1 - y0), 1 - old[3]),
                   old[2], old[3]]
        else:
            left, top, right, bottom = old[0], old[1], old[0] + old[2], old[1] + old[3]
            if "l" in grip:
                left = min(x1, right - self.MIN)
            if "r" in grip:
                right = max(x1, left + self.MIN)
            if "t" in grip:
                top = min(y1, bottom - self.MIN)
            if "b" in grip:
                bottom = max(y1, top + self.MIN)
            reg = [left, top, right - left, bottom - top]
        self.regions[self.mode] = reg
        self.update()

    def mouseReleaseEvent(self, _e):
        if self._drag is None:
            return
        grip, _start, old = self._drag
        self._drag = None
        reg = self.regions.get(self.mode)
        if reg and reg[2] >= self.MIN and reg[3] >= self.MIN:
            if reg != old:
                self.changed.emit(self.mode, [round(v, 4) for v in reg])
        else:
            self.regions[self.mode] = old       # un clic suelto o un rectángulo mínimo no borra la zona
        self.update()
