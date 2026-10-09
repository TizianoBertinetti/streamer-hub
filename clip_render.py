"""ffmpeg para el Clipper: cortar sin recodificar, miniaturas, medir videos y exportar.

Exportar arma un solo comando de ffmpeg con el recorte (entrada y salida), el formato y los
textos (subtítulos y título, en un archivo .ass). Formatos:
  original     como se grabó (16:9)
  cam_top      vertical 9:16: la cámara arriba y el juego abajo
  blur         vertical: el video entero al medio y el mismo video desenfocado de fondo
  crop         vertical: un recorte del centro (o de donde esté marcado el juego)
Las zonas (cámara, juego) van en fracciones del cuadro: [x, y, ancho, alto] entre 0 y 1.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys

LAYOUTS = (
    ("original", "Original (horizontal)"),
    ("cam_top", "Vertical: cámara arriba y juego abajo"),
    ("blur", "Vertical: video al medio con fondo desenfocado"),
    ("crop", "Vertical: recorte del centro"),
)
LAYOUT_NAMES = dict(LAYOUTS)
VERTICAL = (1080, 1920)
NO_WINDOW = 0x08000000 if sys.platform == "win32" else 0   # que ffmpeg no abra una consola


def ffmpeg_bin(name="ffmpeg"):
    return shutil.which(name) or ""


def run(args, timeout=120, cwd=None):
    """Corre un comando y devuelve (código, salida de error)."""
    try:
        p = subprocess.run(args, capture_output=True, timeout=timeout, cwd=cwd, creationflags=NO_WINDOW)
        return p.returncode, p.stderr.decode("utf-8", "replace")
    except (OSError, subprocess.TimeoutExpired) as e:
        return -1, str(e)


def probe(path) -> dict:
    """{"duration", "width", "height", "fps"} del video (vacío si no se pudo leer)."""
    exe = ffmpeg_bin("ffprobe")
    if not exe or not os.path.exists(path):
        return {}
    try:
        p = subprocess.run([exe, "-v", "error", "-print_format", "json", "-show_format", "-show_streams", path],
                           capture_output=True, timeout=30, creationflags=NO_WINDOW)
        data = json.loads(p.stdout.decode("utf-8", "replace") or "{}")
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return {}
    info = {"duration": float((data.get("format") or {}).get("duration") or 0)}
    for s in data.get("streams", []):
        if s.get("codec_type") == "video" and "width" not in info:
            info["width"], info["height"] = int(s.get("width") or 0), int(s.get("height") or 0)
            num, _, den = str(s.get("avg_frame_rate") or "0/1").partition("/")
            try:
                info["fps"] = round(float(num) / float(den or 1), 2)
            except (ValueError, ZeroDivisionError):
                info["fps"] = 0
        if s.get("codec_type") == "audio":
            info["audio"] = True
    return info


def cut_copy(src, dest, start=0.0, duration=None):
    """Corta sin recodificar (rápido; arranca en el keyframe más cercano)."""
    args = [ffmpeg_bin(), "-y", "-v", "error", "-ss", f"{max(0.0, start):.3f}", "-i", src]
    if duration:
        args += ["-t", f"{duration:.3f}"]
    args += ["-map", "0:v:0?", "-map", "0:a:0?", "-c", "copy", "-movflags", "+faststart", dest]
    code, err = run(args)
    return code == 0 and os.path.exists(dest), err.strip()[-300:]


def make_thumb(src, dest, at=None, width=480):
    if at is None:
        at = max(0.0, probe(src).get("duration", 2) * 0.5)
    code, _ = run([ffmpeg_bin(), "-y", "-v", "error", "-ss", f"{at:.2f}", "-i", src, "-frames:v", "1",
                   "-vf", f"scale={width}:-2", "-q:v", "4", dest])
    return code == 0 and os.path.exists(dest)


def frame_png(src, dest, at, width=960):
    """Un cuadro del video (para marcar la cámara y para la vista previa)."""
    code, _ = run([ffmpeg_bin(), "-y", "-v", "error", "-ss", f"{max(0.0, at):.3f}", "-i", src,
                   "-frames:v", "1", "-vf", f"scale={width}:-2", dest])
    return code == 0 and os.path.exists(dest)


_encoders = None


def encoders():
    """Codificadores H.264 que andan en esta compu, del más rápido al más compatible.
    ffmpeg lista NVENC/AMF/QSV aunque no haya placa: se prueban con un cuadro (una vez)."""
    global _encoders
    if _encoders is None:
        try:
            out = subprocess.run([ffmpeg_bin(), "-hide_banner", "-encoders"], capture_output=True, timeout=20,
                                 creationflags=NO_WINDOW).stdout.decode("utf-8", "replace")
        except (OSError, subprocess.TimeoutExpired):
            out = ""
        found = []
        for name in ("h264_nvenc", "h264_amf", "h264_qsv"):
            if f" {name} " not in out:
                continue
            code, _ = run([ffmpeg_bin(), "-v", "error", "-f", "lavfi", "-i", "color=c=black:s=320x240:d=0.2",
                           "-frames:v", "2", "-c:v", name, "-f", "null", "-"], timeout=20)
            if code == 0:
                found.append(name)
        _encoders = found + ["libx264"]
    return list(_encoders)


ENCODER_NAMES = {"h264_nvenc": "NVIDIA (NVENC)", "h264_amf": "AMD (AMF)", "h264_qsv": "Intel (Quick Sync)",
                 "libx264": "Procesador (x264)"}


def encoder_args(name, quality="alta"):
    """Alta ~10 Mb/s (de sobra para TikTok/Shorts en 1080×1920), media ~6 Mb/s."""
    rate, peak, crf = {"media": ("6M", "9M", 25)}.get(quality, ("10M", "14M", 21))
    if name == "h264_nvenc":
        return ["-c:v", name, "-preset", "p5", "-rc", "vbr", "-cq", str(crf + 2), "-b:v", rate, "-maxrate", peak]
    if name == "h264_amf":
        return ["-c:v", name, "-quality", "quality", "-rc", "vbr_peak", "-b:v", rate, "-maxrate", peak]
    if name == "h264_qsv":
        return ["-c:v", name, "-b:v", rate, "-maxrate", peak]
    return ["-c:v", "libx264", "-preset", "veryfast", "-crf", str(crf), "-maxrate", peak, "-bufsize", peak]


def _even(v):
    v = int(round(v))
    return v - (v % 2)


def rect_px(rect, w, h):
    """[x, y, ancho, alto] en fracciones -> píxeles pares dentro del cuadro."""
    x, y, rw, rh = [min(1.0, max(0.0, float(v))) for v in rect]
    rw, rh = max(rw, 0.02), max(rh, 0.02)
    px, py = _even(x * w), _even(y * h)
    pw, ph = _even(min(rw, 1 - x) * w), _even(min(rh, 1 - y) * h)
    return px, py, max(2, pw), max(2, ph)


def fit_crop(center_rect, w, h, aspect):
    """El recorte más grande con la proporción `aspect` (ancho/alto) centrado en la zona marcada."""
    if center_rect:
        x, y, rw, rh = center_rect
        cx, cy = (x + rw / 2) * w, (y + rh / 2) * h
    else:
        cx, cy = w / 2, h / 2
    cw, ch = (w, w / aspect) if w / h < aspect else (h * aspect, h)
    cw, ch = _even(cw), _even(ch)
    px = min(max(0, cx - cw / 2), w - cw)
    py = min(max(0, cy - ch / 2), h - ch)
    return _even(px), _even(py), cw, ch


def cam_height(cam_rect, w, h):
    """Alto de la cámara en el video vertical: según su forma, entre un cuarto y la mitad."""
    _, _, cw, ch = rect_px(cam_rect, w, h)
    want = VERTICAL[0] * ch / max(cw, 1)
    return _even(min(max(want, VERTICAL[1] * 0.25), VERTICAL[1] * 0.5))


def video_filter(layout, w, h, cam=None, game=None, ass=None):
    """Filtro de video (filter_complex) que deja la salida en [v]."""
    W, H = VERTICAL
    subs = f",ass={ass}" if ass else ""
    if layout == "cam_top" and cam:
        top = cam_height(cam, w, h)
        cx, cy, cw, ch = rect_px(cam, w, h)
        gx, gy, gw, gh = fit_crop(game, w, h, W / (H - top))
        return (f"[0:v]split=2[c][g];"
                f"[c]crop={cw}:{ch}:{cx}:{cy},scale={W}:{top}:force_original_aspect_ratio=increase,"
                f"crop={W}:{top},setsar=1[top];"
                f"[g]crop={gw}:{gh}:{gx}:{gy},scale={W}:{H - top},setsar=1[bottom];"
                f"[top][bottom]vstack=inputs=2,format=yuv420p{subs}[v]")
    if layout == "blur":
        return (f"[0:v]split=2[b][f];"
                f"[b]scale={W // 4}:{H // 4}:force_original_aspect_ratio=increase,crop={W // 4}:{H // 4},"
                f"boxblur=10:2,scale={W}:{H},setsar=1[bg];"
                f"[f]scale={W}:-2,setsar=1[fg];"
                f"[bg][fg]overlay=(W-w)/2:(H-h)/2,format=yuv420p{subs}[v]")
    if layout in ("crop", "cam_top"):
        gx, gy, gw, gh = fit_crop(game, w, h, W / H)
        return f"[0:v]crop={gw}:{gh}:{gx}:{gy},scale={W}:{H},setsar=1,format=yuv420p{subs}[v]"
    return f"[0:v]format=yuv420p{subs}[v]"


def output_size(layout, w, h):
    return (w, h) if layout == "original" else VERTICAL


def export_args(src, dest, start, end, layout, w, h, cam=None, game=None, ass=None, encoder="libx264",
                quality="alta"):
    """Comando completo de ffmpeg para exportar (correr con cwd en la carpeta del .ass)."""
    dur = max(0.1, end - start)
    return ([ffmpeg_bin(), "-y", "-hide_banner", "-v", "error", "-progress", "pipe:1", "-nostats",
             "-ss", f"{max(0.0, start):.3f}", "-t", f"{dur:.3f}", "-i", src,
             "-filter_complex", video_filter(layout, w, h, cam, game, ass),
             "-map", "[v]", "-map", "0:a:0?"]
            + encoder_args(encoder, quality)
            + ["-c:a", "aac", "-b:a", "160k",
               "-movflags", "+faststart", dest])


def parse_progress(line, total):
    """Línea de -progress -> fracción hecha (o None)."""
    key, _, value = line.strip().partition("=")
    if key in ("out_time_us", "out_time_ms"):
        try:
            return min(1.0, max(0.0, int(value) / 1e6 / max(total, 0.1)))
        except ValueError:
            return None
    if key == "progress" and value == "end":
        return 1.0
    return None


def preview_frame(src, dest, at, layout, w, h, cam=None, game=None, ass=None, cwd=None, width=360):
    """Un cuadro de cómo va a quedar la exportación (con textos), achicado para la app."""
    vf = video_filter(layout, w, h, cam, game, ass)
    vf = vf[:-len("[v]")] + f",scale={width}:-2[v]"
    code, err = run([ffmpeg_bin(), "-y", "-v", "error", "-ss", f"{max(0.0, at):.3f}", "-i", src,
                     "-filter_complex", vf, "-map", "[v]", "-frames:v", "1", dest], timeout=60, cwd=cwd)
    return code == 0 and os.path.exists(dest), err.strip()[-300:]
